use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::{Arc, OnceLock};

use engine_reference_values::fixed_tokens::FixedToken;
use dataset::definitions::{Definitions, IdeaName, IdeaNameQuery};
use dataset::fold::{self, Dataset, Facts, Fold, HOLDER_TABLES, Holders, Hour, In, Input, Seed, Stored};
use dataset::keyed::{Keyed, NameKey, Named};
use dataset::handover::{self, Kept, Scalars, StateKey};
use dataset::parts::{self, Row};
use dataset::rows::{Population, reason};
use dataset::uncounted::{Hole, Uncounted};
use dataset::{Arg, Cadence, CellKind, ColumnSpec, Descriptor, Names, ParamSpec, Scripted, Shape, Shown, TextScope};

use crate::feed_logs;
use crate::occurrence::{self, Aim, DecisionScope};
use replay_data::rows::{PowerCause, PowerCurrency, PowerDailyCostKind, PowerItemRow, PowerObjectKind, PowerSpendCoverageRow, TableId};
use widget_data::model::{Cell, Codec, CodecError, Column, Paint, Reader, Writer};
use widget_data::{Bound, Fixed, Format, NumberFormat, Text, TextValue, Value};
use crate::feed_logs::text_of;
use dataset::log::hour_of;

mod national_focus;

use national_focus::{Focuses, Pick, Role};

pub const CURRENCY: ParamSpec = ParamSpec {
    name: "currency",
    choices: &["political", "command"],
    default: "political",
    meaning: "Which power currency to accumulate: political power (PP) or command power (CP)",
};

pub const LAST: ColumnSpec = ColumnSpec::new(
    "last",
    CellKind::Value,
    "The latest game hour a payment or daily charge was read for this category or item; empty on the owner's whole row",
)
.label("Last")
.unit("Hour");

pub const GAINED: ColumnSpec = ColumnSpec::new(
    "gained",
    CellKind::Value,
    "Cumulative power gained before the cap since the country's first covered hour in the branch, across loads, in hundred-thousandths of a point; populated on the owner's whole row",
)
.label("Gained")
.decimals(5)
.unit("Points");

pub(crate) const LOST_AT_CAP: ColumnSpec = ColumnSpec::new(
    "lost-at-cap",
    CellKind::Value,
    "Cumulative power lost at the cap since the country's first covered hour in the branch, across loads, in hundred-thousandths of a point; populated on the owner's whole row",
)
.label("Lost At Cap")
.decimals(5)
.unit("Points");

const SPENT_SPEC: ColumnSpec = ColumnSpec::new(
    parts::VALUE,
    CellKind::Value,
    "Cumulative power spent since the country's first covered hour in the branch, across loads, in hundred-thousandths of a point",
)
.label("Spent")
.decimals(5)
.unit("Points");

const COLUMNS: [ColumnSpec; 11] = {
    let base = parts::columns(SPENT_SPEC);
    [base[0], base[1], base[2], base[3], base[4], base[5], base[6], base[7], LAST, GAINED, LOST_AT_CAP]
};

pub(crate) static POWER_SPENDING: Descriptor = Descriptor {
    name: "politics.power-spending",
    version: 12,
    title: "Power spending",
    shape: Shape::Table,
    key: "A parts table keyed by owner (TAG#slot), category (TAG#slot/category), the kind a category splits into where the recording's content definitions give one (TAG#slot/category/kind: a decision's category, an advisor's idea category, the days saved up for a national focus) and item (TAG#slot/category/item, or TAG#slot/kind/item under a kind) for cumulative spending since the country's first covered hour in the branch. A national focus is one category: what the daily political power cost charged for a running focus (the mod stack's gain_focus modifier, on each day a focus was running at the daily update), and what each pick charged for the days saved up before it; what the game gives back for a dropped focus is taken off what was paid for it and is not in gained",
    columns: &COLUMNS,
    cadence: Cadence::Hourly,
    content: true,
    params: &[CURRENCY],
    missing: "The hour is refused, naming why, while who holds each tag or PowerSpendCoverage is not complete; before a country's first covered hour in the branch its whole row is not recorded with the coverage reason; the sums run on across loads and gaps, and after a coverage hole in PowerSpendCoverage, PowerSpendPayments or PowerSpendDays, a gap or hours missed at a load, nothing is summed over the hours not covered and the country's sums are at least what was counted, with that reason; a hole every country shares (a table not complete, a gap or hours missed at a load) is said from the hours the fold could not count from it on, with each cause and its dates, a load whose run starts at its parent's last hour (the pause there alone when the run is handed the parent's reading of that hour) included, so the words grow with later loads; a run's first hour, whose backlog the recorder does not count, is not a hole; payments with missing costs or items missing from PowerItems carry their named reasons; unlocalised content keys show as partial text with the key and reason; an item the recording's content definitions cannot group stays under its category with why",
};

const COV_FIELDS: [&str; 4] = ["political", "command", "reason", "input_reason"];
const PAY_FIELDS: [&str; 7] = ["ordinal", "known", "payments", "unknown", "uncovered", "latest_hour", "latest_sequence"];
const DAY_FIELDS: [&str; 8] = ["ordinal", "day", "days", "payments", "charge", "unknown", "uncovered", "credits"];
const GAIN_FIELDS: [&str; 5] = ["gained", "capped", "days", "unknown_days", "unmatched"];
const ITEM_FIELDS: [&str; 13] = [
    "kind",
    "currency",
    "cause",
    "component",
    "charged",
    "action",
    "item_token",
    "item_key",
    "slot_key",
    "character",
    "object_kind",
    "object_reference",
    "target_country",
];
const LEXICAL_FIELDS: [&str; 1] = ["literal"];
const LINK_FIELDS: [&str; 1] = ["canonical_slot"];
const CHAR_FIELDS: [&str; 2] = ["token", "name_token_id"];
const LEADER_FIELDS: [&str; 1] = ["character_id"];
const ORG_FIELDS: [&str; 2] = ["token", "name"];
const MODIFIER_FIELDS: [&str; 2] = ["name_key", "argument"];
const APPEARANCE_FIELDS: [&str; 3] = ["cosmetic_tag", "name_tag", "original_tag"];
const PARTY_FIELDS: [&str; 2] = ["is_ruling", "token"];

const COV: usize = 2;
const PAYMENTS: usize = 3;
const DAYS: usize = 4;
const GAINS: usize = 5;
const ITEMS: usize = 6;
const LEXICAL: usize = 7;
const LINKS: usize = 8;
const CHARACTERS: usize = 9;
const LEADERS: usize = 10;
const ORGS: usize = 11;
const MODIFIERS: usize = 12;
const APPEARANCE: usize = 13;
const PARTIES: usize = 14;
const FOCUS: usize = 15;
const CHANGES: usize = 16;

const COST_MODIFIER_INDEX: u128 = 0x26;
const OTHER_CATEGORY: &str = "notIdentified";
const COVERAGE_NOT_RECORDED: &str = "Whether all political power spending was recorded is not known";
const COVERAGE_INCOMPLETE: &str = "Spending was not recorded whole";
const ITEM_ABSENT: &str = "Its item was not among the power items read when it was charged";
const COST_NOT_RECORDED: &str = "Some payment costs were not recorded";
const PAYMENTS_UNCOVERED: &str = "Some payments may be missing";
const GAIN_NOT_RECORDED: &str = "Some gains were not recorded";
const LOSS_NOT_RECORDED: &str = "Some losses at the cap were not recorded";
const GAINS_NEVER_RECORDED: &str = "Gains were not recorded";
const NOTHING_SPENT: &str = "Nothing Spent Yet";
pub const MISSED: &str = "Spending in hours the recording missed is not counted";
const UNPLACED_WHY: &str = "Some power spending could not be placed on a country because who holds a tag is not known at this hour";
const SERIES_SLOTS: u8 = 10;

pub static DATASET: Dataset = Dataset {
    descriptor: &POWER_SPENDING,
    inputs: &[
        HOLDER_TABLES[0],
        HOLDER_TABLES[1],
        Input { table: TableId::PowerSpendCoverage, columns: &COV_FIELDS, keyed: true },
        Input { table: TableId::PowerSpendPayments, columns: &PAY_FIELDS, keyed: false },
        Input { table: TableId::PowerSpendDays, columns: &DAY_FIELDS, keyed: false },
        Input { table: TableId::PowerSpendGains, columns: &GAIN_FIELDS, keyed: false },
        Input { table: TableId::PowerItems, columns: &ITEM_FIELDS, keyed: true },
        Input { table: TableId::LexicalTokens, columns: &LEXICAL_FIELDS, keyed: true },
        Input { table: TableId::CountryLinks, columns: &LINK_FIELDS, keyed: true },
        Input { table: TableId::Characters, columns: &CHAR_FIELDS, keyed: true },
        Input { table: TableId::UnitLeaders, columns: &LEADER_FIELDS, keyed: true },
        Input { table: TableId::IndustrialOrganisations, columns: &ORG_FIELDS, keyed: true },
        Input { table: TableId::ModifierDefinitions, columns: &MODIFIER_FIELDS, keyed: true },
        Input { table: TableId::CountryAppearance, columns: &APPEARANCE_FIELDS, keyed: true },
        Input { table: TableId::PoliticalParties, columns: &PARTY_FIELDS, keyed: false },
        Input { table: TableId::Focus, columns: &national_focus::FIELDS, keyed: false },
        Input { table: TableId::CountryPowerChanges, columns: &national_focus::CHANGE_FIELDS, keyed: false },
    ],
    stored: Stored::Form(dataset::form::Form::new(dataset::form::Shape::Total, dataset::form::Carry::None, dataset::form::Served::Hours)),
    seed: Seed::BranchStart,
    series: false,
    open: |instance, facts| {
        let currency = match instance.params.get(CURRENCY.name) {
            Some("command") => PowerCurrency::Command as u8,
            _ => PowerCurrency::Political as u8,
        };
        fold::lent(PowerSpending::new(currency, Arc::clone(&facts.names), Arc::clone(&facts.scripted), Arc::clone(&facts.definitions)), facts, DATASET.inputs)
    },
};

fn state_columns() -> Vec<Column> {
    COLUMNS
        .iter()
        .map(|c| match c.key {
            parts::VALUE | "gained" | "lost-at-cap" => Column::new(c.key, c.label).format(Format::Number(NumberFormat::new(0))),
            "last" => Column::new(c.key, c.label).format(Format::Integer),
            _ => Column::new(c.key, c.label),
        })
        .collect()
}

fn known_text(value: &str) -> TextValue {
    Text::new(value).map_or_else(|_| TextValue::NotRecorded(reason("This text is blank in the recording")), TextValue::Known)
}

fn fixed5(raw: i128) -> Value {
    Fixed::new(raw, 5).map_or_else(|_| Value::NotRecorded(reason("The recorded power figure is out of range")), Value::known)
}

fn fixed5_partial(raw: i128, why: &str, bound: Bound) -> Value {
    match Fixed::new(raw, 5) {
        Ok(fixed) => Value::partial(fixed, reason(why), bound),
        Err(_) => Value::NotRecorded(reason("The recorded power figure is out of range")),
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct SpendAcc {
    known_sum: i128,
    has_known: bool,
    has_unknown: bool,
    has_uncovered: bool,
}

impl SpendAcc {
    fn add(&mut self, charge: Option<i64>, unknown: bool, uncovered: bool) {
        match charge {
            Some(amount) => {
                self.known_sum = self.known_sum.saturating_add(i128::from(amount));
                self.has_known = true;
                if uncovered {
                    self.has_uncovered = true;
                }
                if unknown {
                    self.has_unknown = true;
                }
            }
            None => {
                self.has_unknown = true;
            }
        }
    }

    fn value(&self, short: Option<&str>) -> Value {
        if self.has_unknown && !self.has_known {
            return Value::NotRecorded(reason(COST_NOT_RECORDED));
        }
        let (own, bound) = if self.has_unknown {
            (Some(COST_NOT_RECORDED), Bound::AtLeast)
        } else if self.has_uncovered {
            (Some(PAYMENTS_UNCOVERED), Bound::Partial)
        } else {
            (None, Bound::AtLeast)
        };
        match (own, short) {
            (None, None) => fixed5(self.known_sum),
            (Some(why), None) | (None, Some(why)) => fixed5_partial(self.known_sum, why, bound),
            (Some(own), Some(short)) => fixed5_partial(self.known_sum, &format!("{own}; {short}"), bound),
        }
    }

    fn reason_note<'a>(&self, short: Option<&'a str>) -> Option<&'a str> {
        if self.has_unknown {
            Some(COST_NOT_RECORDED)
        } else if self.has_uncovered {
            Some(PAYMENTS_UNCOVERED)
        } else {
            short
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct GainAcc {
    seen: bool,
    sum: i128,
    reason: Option<Hole>,
}

impl GainAcc {
    fn add(&mut self, amount: Option<i64>, exact: bool, missing: &str) {
        self.seen = true;
        match amount {
            Some(value) => self.sum = self.sum.saturating_add(i128::from(value)),
            None => {
                self.reason.get_or_insert_with(|| Hole::Said(missing.to_owned()));
            }
        }
        if !exact {
            self.reason.get_or_insert_with(|| Hole::Said(missing.to_owned()));
        }
    }

    fn record_gap(&mut self, why: &str, from: Option<i32>) -> bool {
        if self.reason.is_none() {
            self.reason = Some(Hole::of(why, from));
            true
        } else {
            false
        }
    }

    fn value(&self, uncounted: &Uncounted) -> Value {
        let why = self.reason.as_ref().map(|hole| hole.text(uncounted, MISSED));
        if !self.seen {
            return Value::NotRecorded(reason(why.as_deref().unwrap_or(GAINS_NEVER_RECORDED)));
        }
        match why {
            Some(why) => fixed5_partial(self.sum, &why, Bound::Partial),
            None => fixed5(self.sum),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
struct ResolvedItem {
    category_id: String,
    category_name: Said,
    category_paint: Option<Paint>,
    kind: Option<(String, Said)>,
    item_key: Option<(u64, u64)>,
    item_name: Said,
    note: Option<String>,
    role: Option<Role>,
}

fn running_item() -> ResolvedItem {
    let (category_id, category_name, paint) = cause_category(PowerCause::Focus);
    ResolvedItem {
        category_id: category_id.to_owned(),
        category_name: Said::known(category_name),
        category_paint: Some(Paint::Series(paint)),
        kind: None,
        item_key: Some(RUNNING),
        item_name: Said::known("While Running"),
        note: None,
        role: None,
    }
}

const RUNNING: national_focus::Id = (0, 0);

fn focus_id(token: &str) -> national_focus::Id {
    let mut id = Hasher128::new();
    id.str(token);
    id.finish()
}

enum FocusPayment {
    Picked { resolved: Box<ResolvedItem>, charge: Option<i64>, unknown: bool, uncovered: bool },
    Returned { focus: national_focus::Id, amount: i64 },
}

#[derive(Clone, Debug, PartialEq)]
struct ItemSpend {
    name: Said,
    acc: SpendAcc,
    last: i32,
    note: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
struct KindSpend {
    name: Said,
    acc: SpendAcc,
    last: i32,
    items: BTreeMap<(u64, u64), ItemSpend>,
}

#[derive(Clone, Debug, PartialEq)]
struct CategorySpend {
    name: Said,
    paint: Option<Paint>,
    acc: SpendAcc,
    last: i32,
    note: Option<String>,
    kinds: BTreeMap<String, KindSpend>,
    items: BTreeMap<(u64, u64), ItemSpend>,
}

#[derive(Clone, Debug, Default, PartialEq)]
struct HolderSpend {
    seen_covered: bool,
    pending_reason: Option<String>,
    short: Option<Hole>,
    total: SpendAcc,
    categories: BTreeMap<String, CategorySpend>,
    gained: GainAcc,
    lost_at_cap: GainAcc,
}

impl HolderSpend {
    fn coverage(&self) -> HolderSpend {
        HolderSpend {
            seen_covered: self.seen_covered,
            pending_reason: self.pending_reason.clone(),
            short: self.short.clone(),
            gained: self.gained.clone(),
            lost_at_cap: self.lost_at_cap.clone(),
            ..HolderSpend::default()
        }
    }

    fn covers(&self, probe: &HolderSpend) -> bool {
        self.seen_covered == probe.seen_covered && self.pending_reason == probe.pending_reason && self.short == probe.short && self.gained == probe.gained && self.lost_at_cap == probe.lost_at_cap
    }

    fn record_spend_gap(&mut self, why: &str, from: Option<i32>) -> bool {
        if self.seen_covered {
            if self.short.is_none() {
                self.short = Some(Hole::of(why, from));
                return true;
            }
            false
        } else if self.pending_reason.as_deref() != Some(why) {
            self.pending_reason = Some(why.to_owned());
            true
        } else {
            false
        }
    }

    fn record_gain_gap(&mut self, why: &str, from: Option<i32>) -> bool {
        let a = self.gained.record_gap(why, from);
        let b = self.lost_at_cap.record_gap(why, from);
        a || b
    }

    fn missing(&self) -> bool {
        self.seen_covered && (self.short.is_none() || self.gained.reason.is_none() || self.lost_at_cap.reason.is_none())
    }

    fn apply_spend(&mut self, resolved: &ResolvedItem, charge: Option<i64>, unknown: bool, uncovered: bool, hour: i32) {
        self.total.add(charge, unknown, uncovered);
        let cat = self.categories.entry(resolved.category_id.clone()).or_insert_with(|| CategorySpend {
            name: resolved.category_name.clone(),
            paint: resolved.category_paint,
            acc: SpendAcc::default(),
            last: hour,
            note: None,
            kinds: BTreeMap::new(),
            items: BTreeMap::new(),
        });
        cat.acc.add(charge, unknown, uncovered);
        cat.last = cat.last.max(hour);
        if resolved.item_key.is_none()
            && let Some(ref note) = resolved.note
        {
            cat.note.get_or_insert_with(|| note.clone());
        }
        let items = match &resolved.kind {
            Some((kind_id, kind_name)) if resolved.item_key.is_some() => {
                let kind = cat.kinds.entry(kind_id.clone()).or_insert_with(|| KindSpend { name: kind_name.clone(), acc: SpendAcc::default(), last: hour, items: BTreeMap::new() });
                kind.acc.add(charge, unknown, uncovered);
                kind.last = kind.last.max(hour);
                &mut kind.items
            }
            _ => &mut cat.items,
        };
        if let Some(key) = resolved.item_key {
            let item = items.entry(key).or_insert_with(|| ItemSpend {
                name: resolved.item_name.clone(),
                acc: SpendAcc::default(),
                last: hour,
                note: resolved.note.clone(),
            });
            item.acc.add(charge, unknown, uncovered);
            item.last = item.last.max(hour);
        }
    }

    fn take_back(&mut self, category: &str, kind: Option<&str>, item: (u64, u64), most: i128) -> i128 {
        let Some(cat) = self.categories.get_mut(category) else { return 0 };
        let mut kind = match kind {
            Some(kind) => match cat.kinds.get_mut(kind) {
                Some(kind) => Some(kind),
                None => return 0,
            },
            None => None,
        };
        let items = kind.as_mut().map_or(&mut cat.items, |kind| &mut kind.items);
        let Some(item) = items.get_mut(&item) else { return 0 };
        let returned = most.min(item.acc.known_sum).max(0);
        item.acc.known_sum -= returned;
        if let Some(kind) = kind {
            kind.acc.known_sum -= returned;
        }
        cat.acc.known_sum -= returned;
        self.total.known_sum -= returned;
        returned
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
struct RowId(u32, u8, u64, u64, u64);

impl StateKey for RowId {
    fn put(self, w: &mut Writer) {
        (self.0, self.1, self.2, self.3, self.4).put(w);
    }

    fn take(r: &mut Reader<'_>) -> Result<Self, CodecError> {
        let (slot, level, category, a, b) = <(u32, u8, u64, u64, u64)>::take(r)?;
        Ok(RowId(slot, level, category, a, b))
    }
}

const CARRY_VERSION: u8 = 3;
const SCALARS: u8 = handover::OWN;
const ORDINALS: u8 = handover::OWN + 2;
const HOLDER_META: u8 = handover::OWN + 3;
const CAT_META: u8 = handover::OWN + 4;
const KIND_META: u8 = handover::OWN + 5;
const ITEM_REC: u8 = handover::OWN + 6;
const UNCOUNTED: u8 = handover::OWN + 7;
const FOCUSES: [u8; 3] = [handover::OWN + 9, handover::OWN + 10, handover::OWN + 11];

fn put_text(text: &str, w: &mut Writer) {
    w.str(text);
}

fn put_acc(acc: &SpendAcc, w: &mut Writer) {
    w.i128(acc.known_sum);
    w.bool(acc.has_known);
    w.bool(acc.has_unknown);
    w.bool(acc.has_uncovered);
}

fn acc_of(r: &mut Reader<'_>) -> Result<SpendAcc, CodecError> {
    Ok(SpendAcc { known_sum: r.i128()?, has_known: r.bool()?, has_unknown: r.bool()?, has_uncovered: r.bool()? })
}

fn put_gain(gain: &GainAcc, w: &mut Writer) {
    w.bool(gain.seen);
    w.i128(gain.sum);
    w.opt(&gain.reason, |w, hole| hole.put(w));
}

fn gain_of(r: &mut Reader<'_>) -> Result<GainAcc, CodecError> {
    Ok(GainAcc { seen: r.bool()?, sum: r.i128()?, reason: r.opt(Hole::take)? })
}

fn carry_hash120(feed: impl FnOnce(&mut Hasher128)) -> u128 {
    let mut h = Hasher128::new();
    feed(&mut h);
    let (a, b) = h.finish();
    ((u128::from(a) << 64) | u128::from(b)) & handover::LOW
}

fn cat_carry_key(slot: u32, cat_id: &str) -> u128 {
    handover::key(CAT_META, carry_hash120(|h| {
        h.word(u64::from(slot));
        h.str(cat_id);
    }))
}

fn kind_carry_key(slot: u32, cat_id: &str, kind_id: &str) -> u128 {
    handover::key(KIND_META, carry_hash120(|h| {
        h.word(u64::from(slot));
        h.str(cat_id);
        h.str(kind_id);
    }))
}

fn item_carry_key(slot: u32, cat_id: &str, kind_id: Option<&str>, item_key: (u64, u64)) -> u128 {
    handover::key(ITEM_REC, carry_hash120(|h| {
        h.word(u64::from(slot));
        h.str(cat_id);
        match kind_id {
            Some(k) => {
                h.word(1);
                h.str(k);
            }
            None => h.word(0),
        }
        h.word(item_key.0);
        h.word(item_key.1);
    }))
}

fn put_holder_meta(slot: u32, hs: &HolderSpend, w: &mut Writer) {
    slot.put(w);
    w.bool(hs.seen_covered);
    w.opt(&hs.pending_reason, |w, why| put_text(why, w));
    w.opt(&hs.short, |w, hole| hole.put(w));
    put_acc(&hs.total, w);
    put_gain(&hs.gained, w);
    put_gain(&hs.lost_at_cap, w);
}

fn holder_meta_of(r: &mut Reader<'_>) -> Result<(u32, HolderSpend), CodecError> {
    let slot = u32::take(r)?;
    let seen_covered = r.bool()?;
    let pending_reason = r.opt(text_of)?;
    let short = r.opt(Hole::take)?;
    let total = acc_of(r)?;
    let gained = gain_of(r)?;
    let lost_at_cap = gain_of(r)?;
    Ok((slot, HolderSpend { seen_covered, pending_reason, short, total, categories: BTreeMap::new(), gained, lost_at_cap }))
}

fn put_cat_meta(slot: u32, cat_id: &str, cat: &CategorySpend, w: &mut Writer) {
    slot.put(w);
    w.str(cat_id);
    put_said(&cat.name, w);
    w.opt(&cat.paint, |w, paint| paint.encode(w));
    put_acc(&cat.acc, w);
    w.i64(i64::from(cat.last));
    w.opt(&cat.note, |w, note| put_text(note, w));
}

fn cat_meta_of(r: &mut Reader<'_>) -> Result<(u32, String, CategorySpend), CodecError> {
    let slot = u32::take(r)?;
    let cat_id = text_of(r)?;
    let name = said_of(r)?;
    let paint = r.opt(Paint::decode)?;
    let acc = acc_of(r)?;
    let last = hour_of(r)?;
    let note = r.opt(text_of)?;
    Ok((slot, cat_id, CategorySpend { name, paint, acc, last, note, kinds: BTreeMap::new(), items: BTreeMap::new() }))
}

fn put_kind_meta(slot: u32, cat_id: &str, kind_id: &str, kind: &KindSpend, w: &mut Writer) {
    slot.put(w);
    w.str(cat_id);
    w.str(kind_id);
    put_said(&kind.name, w);
    put_acc(&kind.acc, w);
    w.i64(i64::from(kind.last));
}

fn kind_meta_of(r: &mut Reader<'_>) -> Result<(u32, String, String, KindSpend), CodecError> {
    let slot = u32::take(r)?;
    let cat_id = text_of(r)?;
    let kind_id = text_of(r)?;
    let name = said_of(r)?;
    let acc = acc_of(r)?;
    let last = hour_of(r)?;
    Ok((slot, cat_id, kind_id, KindSpend { name, acc, last, items: BTreeMap::new() }))
}

fn put_item_rec(slot: u32, cat_id: &str, kind_id: Option<&str>, item_key: (u64, u64), item: &ItemSpend, w: &mut Writer) {
    slot.put(w);
    w.str(cat_id);
    w.opt(&kind_id, |w, k| w.str(k));
    w.u64(item_key.0);
    w.u64(item_key.1);
    put_said(&item.name, w);
    put_acc(&item.acc, w);
    w.i64(i64::from(item.last));
    w.opt(&item.note, |w, note| put_text(note, w));
}

fn item_rec_of(r: &mut Reader<'_>) -> Result<(u32, String, Option<String>, (u64, u64), ItemSpend), CodecError> {
    let slot = u32::take(r)?;
    let cat_id = text_of(r)?;
    let kind_id = r.opt(text_of)?;
    let item_key = (r.u64()?, r.u64()?);
    let name = said_of(r)?;
    let acc = acc_of(r)?;
    let last = hour_of(r)?;
    let note = r.opt(text_of)?;
    Ok((slot, cat_id, kind_id, item_key, ItemSpend { name, acc, last, note }))
}

fn put_resolved(item: &ResolvedItem, w: &mut Writer) {
    w.str(&item.category_id);
    put_said(&item.category_name, w);
    w.opt(&item.category_paint, |w, paint| paint.encode(w));
    w.opt(&item.kind, |w, (kind_id, kind_name)| {
        w.str(kind_id);
        put_said(kind_name, w);
    });
    w.opt(&item.item_key, |w, &(a, b)| {
        w.u64(a);
        w.u64(b);
    });
    put_said(&item.item_name, w);
    w.opt(&item.note, |w, note| put_text(note, w));
    w.opt(&item.role, |w, role| role.put(w));
}

fn resolved_of(r: &mut Reader<'_>) -> Result<ResolvedItem, CodecError> {
    Ok(ResolvedItem {
        category_id: text_of(r)?,
        category_name: said_of(r)?,
        category_paint: r.opt(Paint::decode)?,
        kind: r.opt(|r| Ok((text_of(r)?, said_of(r)?)))?,
        item_key: r.opt(|r| Ok((r.u64()?, r.u64()?)))?,
        item_name: said_of(r)?,
        note: r.opt(text_of)?,
        role: r.opt(Role::take)?,
    })
}

impl RowId {
    fn whole(slot: u32) -> Self {
        Self(slot, 0, 0, 0, 0)
    }

    fn category(slot: u32, cat_id: &str) -> Self {
        Self(slot, 1, hash64(cat_id), 0, 0)
    }

    fn item(slot: u32, cat_id: &str, key: (u64, u64)) -> Self {
        Self(slot, 2, hash64(cat_id), key.0, key.1)
    }

    fn kind(slot: u32, cat_id: &str, kind_id: &str) -> Self {
        Self(slot, 3, hash64(cat_id), hash64(kind_id), 0)
    }
}

fn hash64(text: &str) -> u64 {
    let mut h: u64 = 0xCBF2_9CE4_8422_2325;
    for &b in text.as_bytes() {
        h = (h ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01B3);
    }
    h
}

struct Fields {
    cov: [usize; 4],
    pay: [usize; 7],
    day: [usize; 8],
    gain: [usize; 5],
    item: [usize; 13],
    lexical: usize,
    link: usize,
    character: [usize; 2],
    leader: usize,
    org: [usize; 2],
    modifier: [usize; 2],
    appearance: [usize; 3],
    party: [usize; 2],
    change: [usize; 6],
}

impl Fields {
    fn new() -> Self {
        Self {
            cov: COV_FIELDS.map(|f| fold::column(TableId::PowerSpendCoverage, f)),
            pay: PAY_FIELDS.map(|f| fold::column(TableId::PowerSpendPayments, f)),
            day: DAY_FIELDS.map(|f| fold::column(TableId::PowerSpendDays, f)),
            gain: GAIN_FIELDS.map(|f| fold::column(TableId::PowerSpendGains, f)),
            item: ITEM_FIELDS.map(|f| fold::column(TableId::PowerItems, f)),
            lexical: fold::column(TableId::LexicalTokens, LEXICAL_FIELDS[0]),
            link: fold::column(TableId::CountryLinks, LINK_FIELDS[0]),
            character: CHAR_FIELDS.map(|f| fold::column(TableId::Characters, f)),
            leader: fold::column(TableId::UnitLeaders, LEADER_FIELDS[0]),
            org: ORG_FIELDS.map(|f| fold::column(TableId::IndustrialOrganisations, f)),
            modifier: MODIFIER_FIELDS.map(|f| fold::column(TableId::ModifierDefinitions, f)),
            appearance: APPEARANCE_FIELDS.map(|f| fold::column(TableId::CountryAppearance, f)),
            party: PARTY_FIELDS.map(|f| fold::column(TableId::PoliticalParties, f)),
            change: national_focus::CHANGE_FIELDS.map(|f| fold::column(TableId::CountryPowerChanges, f)),
        }
    }
}

fn cause_category(cause: PowerCause) -> (&'static str, &'static str, u8) {
    match cause {
        PowerCause::Idea => ("ideas", "Ideas", 0),
        PowerCause::Advisor | PowerCause::AdvisorRemoval => ("advisors", "Advisors", 1),
        PowerCause::Decision | PowerCause::TargetedDecision | PowerCause::DecisionTimeout => ("decisions", "Decisions", 2),
        PowerCause::Diplomacy | PowerCause::JoinWar => ("diplomacy", "Diplomacy", 3),
        PowerCause::WarJustification => ("warJustification", "War Justification", 4),
        PowerCause::Focus | PowerCause::FocusRefund => (national_focus::CATEGORY, "National Focus", 5),
        PowerCause::ScriptEffect | PowerCause::ScaledScriptEffect => ("scriptEffects", "Script Effects", 6),
        PowerCause::Autonomy => ("autonomy", "Autonomy", 7),
        PowerCause::SpyMaster => ("spyMaster", "Spy Master", 8),
        PowerCause::ScientistRecruitment | PowerCause::ScientistFaction => ("scientists", "Scientists", 9),
        PowerCause::ScorchedEarth => ("scorchedEarth", "Scorched Earth", 0),
        PowerCause::PrideOfFleet => ("prideOfFleet", "Pride Of The Fleet", 1),
        PowerCause::Blockade => ("blockade", "Blockade", 2),
        PowerCause::MioPolicy => ("mioPolicy", "Organisation Policies", 3),
        PowerCause::Medal => ("medals", "Medals", 4),
        PowerCause::Console => ("console", "Console", 5),
        PowerCause::ResetSetup => ("setup", "Setup", 6),
        PowerCause::AbilityActivation => ("abilities", "Abilities", 0),
        PowerCause::AbilityUpkeep => ("upkeep", "Upkeep", 1),
        PowerCause::Allocation | PowerCause::AllocationRefund => ("allocation", "Allocation", 2),
        PowerCause::LeaderTrait => ("traits", "Traits", 3),
        PowerCause::LeaderPromotion => ("promotions", "Promotions", 4),
        PowerCause::LeaderAssignment => ("assignments", "Assignments", 5),
        PowerCause::LeaderRecruitment => ("recruitment", "Recruitment", 6),
        PowerCause::Raid => ("raids", "Raids", 7),
        PowerCause::AirAction => ("airActions", "Air Actions", 8),
        PowerCause::PreferredTactic => ("tactics", "Preferred Tactics", 9),
        PowerCause::OfficerUpgrade => ("officerUpgrades", "Officer Upgrades", 7),
        PowerCause::CaptainUpgrade => ("captainUpgrades", "Captain Upgrades", 8),
        PowerCause::TimedActivity => ("timedActivities", "Timed Activities", 9),
        PowerCause::DailyGain => ("dailyDeficit", "Daily Deficit", 4),
        PowerCause::CapCorrection => ("capCorrection", "Cap Correction", 5),
        PowerCause::NotIdentified => (OTHER_CATEGORY, "Other Spending", SERIES_SLOTS),
    }
}

struct Hasher128 {
    a: u64,
    b: u64,
}

impl Hasher128 {
    fn new() -> Self {
        Self { a: 0xCBF2_9CE4_8422_2325, b: 0x8422_2325_CBF2_9CE4 }
    }

    fn bytes(&mut self, bytes: &[u8]) {
        for &byte in bytes {
            self.a = (self.a ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01B3);
            self.b = (self.b ^ u64::from(byte.wrapping_add(17))).wrapping_mul(0x0000_0100_0000_01B3);
        }
    }

    fn word(&mut self, v: u64) {
        self.bytes(&v.to_le_bytes());
    }

    fn opt(&mut self, v: Option<u64>) {
        match v {
            Some(x) => {
                self.word(1);
                self.word(x);
            }
            None => self.word(0),
        }
    }

    fn str(&mut self, s: &str) {
        self.word(s.len() as u64);
        self.bytes(s.as_bytes());
    }

    fn finish(self) -> (u64, u64) {
        (self.a, self.b)
    }
}

fn coverage_reason(code: Option<usize>, input_reason: Option<&[u8]>) -> String {
    let named = code
        .and_then(|c| PowerSpendCoverageRow::REASONS.get(c))
        .filter(|text| !text.is_empty())
        .map(|text| (*text).to_owned());
    let extra = input_reason.filter(|bytes| !bytes.is_empty()).map(|bytes| String::from_utf8_lossy(bytes).into_owned());
    match (named, extra) {
        (Some(named), Some(extra)) => format!("{named} ({extra})"),
        (Some(named), None) => named,
        (None, Some(extra)) => extra,
        (None, None) => COVERAGE_INCOMPLETE.to_owned(),
    }
}

fn utf8_nonempty(bytes: Option<&[u8]>) -> Result<Option<&str>, &'static str> {
    match bytes {
        None | Some([]) => Ok(None),
        Some(raw) => match std::str::from_utf8(raw) {
            Ok(text) if text.is_empty() => Ok(None),
            Ok(text) => Ok(Some(text)),
            Err(_) => Err("Recorded text is not valid UTF-8"),
        },
    }
}

fn append_target(name: TextValue, target: Option<TextValue>) -> TextValue {
    let Some(target) = target else { return name };
    let Some(target_text) = target.text() else { return name };
    match name {
        TextValue::Known(base) => known_text(&format!("{}: {}", base.as_str(), target_text.as_str())),
        TextValue::Partial { text, reason, bound } => match Text::new(format!("{}: {}", text.as_str(), target_text.as_str())) {
            Ok(joined) => TextValue::Partial { text: joined, reason, bound },
            Err(_) => TextValue::Partial { text, reason, bound },
        },
        other => other,
    }
}

#[derive(Clone, Debug, PartialEq)]
struct Said {
    text: TextValue,
    key: NameKey,
}

const SAID_KNOWN: u8 = 0;
const SAID_MISSING: u8 = 1;
const SAID_LOOKED: u8 = 2;
const SAID_LOOKED_WITH: u8 = 3;
const SAID_GOT_OR: u8 = 4;
const SAID_COUNTRY: u8 = 5;
const SAID_APPENDED: u8 = 6;
const SAID_SCOPED: u8 = 7;
const SAID_UNNAMED: u8 = 8;
const CATEGORY_KEY: u8 = 16;
const NO_PAINT: u8 = 17;
const NO_TARGET: u8 = 18;
const NO_COUNTRY_NAME: &str = "Target country has no name at this hour";

fn recorded(text: &str) -> NameKey {
    NameKey::Recorded(Arc::from(text))
}

fn spelled(text: &str) -> NameKey {
    NameKey::Spelling(Arc::from(text))
}

fn got_or(names: &Names, key: &str, fallback: &str) -> TextValue {
    if names.is_withheld(key) {
        return names.text(key);
    }
    names.get(key).ok().flatten().map_or_else(|| known_text(fallback), |text| known_text(&text))
}

fn unnamed_text(fallback: &str, why: &str) -> TextValue {
    Text::new(fallback).map_or_else(|_| TextValue::NotRecorded(reason(why)), |text| TextValue::Partial { text, reason: reason(why), bound: widget_data::Bound::Partial })
}

fn country_text(cell: &Cell) -> TextValue {
    match cell {
        Cell::Text(text) => text.clone(),
        _ => TextValue::NotRecorded(reason(NO_COUNTRY_NAME)),
    }
}

impl Said {
    fn known(text: &str) -> Said {
        Said { text: known_text(text), key: NameKey::List(vec![NameKey::Code(SAID_KNOWN), recorded(text)]) }
    }

    fn missing(why: &str) -> Said {
        Said { text: TextValue::NotRecorded(reason(why)), key: NameKey::List(vec![NameKey::Code(SAID_MISSING), recorded(why)]) }
    }

    fn unnamed(fallback: &str, why: &str) -> Said {
        Said { text: unnamed_text(fallback, why), key: NameKey::List(vec![NameKey::Code(SAID_UNNAMED), recorded(fallback), recorded(why)]) }
    }

    fn looked(names: &Names, key: &str) -> Said {
        Said { text: names.text(key), key: NameKey::List(vec![NameKey::Code(SAID_LOOKED), spelled(key)]) }
    }

    fn looked_with(names: &Names, key: &str, arg: &str) -> Said {
        Said { text: names.text_with(key, &[("ARG", Arg::Text(arg))]), key: NameKey::List(vec![NameKey::Code(SAID_LOOKED_WITH), spelled(key), recorded(arg)]) }
    }

    fn scoped(names: &Names, scripted: &Scripted, key: &str, scope: &TextScope, hour: i32) -> Said {
        Said { text: names.text_in(key, scripted, scope.scope(), hour), key: NameKey::List(vec![NameKey::Code(SAID_SCOPED), scope.key(key, hour)]) }
    }

    fn got_or(names: &Names, key: &str, fallback: &str) -> Said {
        Said { text: got_or(names, key, fallback), key: NameKey::List(vec![NameKey::Code(SAID_GOT_OR), spelled(key), recorded(fallback)]) }
    }

    fn kept(text: TextValue) -> Said {
        let mut w = Writer::default();
        text.encode(&mut w);
        Said { text, key: NameKey::Bytes(Arc::from(w.bytes)) }
    }

    fn country(country: &fold::Country, hour: i32) -> Said {
        match country.key.as_str().split_once('#') {
            Some((tag, _)) if !tag.is_empty() => Said { text: country_text(&country.cells[0]), key: NameKey::List(vec![NameKey::Code(SAID_COUNTRY), recorded(tag), NameKey::Hour(hour)]) },
            _ => Said::kept(country_text(&country.cells[0])),
        }
    }

    fn appended(self, target: Option<Said>) -> Said {
        let target_key = target.as_ref().map_or(NameKey::Code(NO_TARGET), |target| target.key.clone());
        Said { text: append_target(self.text, target.map(|target| target.text)), key: NameKey::List(vec![NameKey::Code(SAID_APPENDED), self.key, target_key]) }
    }
}

const BUILT_IN: &[&str] = &[
    "Other Spending",
    "Organisation Upkeep",
    "Daily Costs",
    "Ability Upkeep",
    "Daily Deficit",
    "National Focus",
    "While Running",
    "Saved Days",
    "War Justification",
    "Script Effects",
    "Spy Master",
    "Scorched Earth",
    "Pride Of The Fleet",
    "Organisation Policies",
    "Air Actions",
    "Preferred Tactics",
    "Officer Upgrades",
    "Captain Upgrades",
    "Timed Activities",
    "Cap Correction",
];

fn unnamed_character(cause: Option<PowerCause>) -> &'static str {
    match cause {
        Some(PowerCause::Advisor | PowerCause::AdvisorRemoval) => "Unnamed Advisor",
        Some(PowerCause::ScientistRecruitment | PowerCause::ScientistFaction) => "Unnamed Scientist",
        _ => "Unnamed Commander",
    }
}

fn retitled(text: &str) -> &str {
    BUILT_IN.iter().copied().find(|label| label.eq_ignore_ascii_case(text)).unwrap_or(text)
}

fn put_said(said: &Said, w: &mut Writer) {
    said.text.encode(w);
    said.key.put(w);
}

fn said_of(r: &mut Reader<'_>) -> Result<Said, CodecError> {
    Ok(Said { text: TextValue::decode(r)?, key: NameKey::take(r)? })
}

fn said_text(facts: &Facts, key: &NameKey) -> Option<TextValue> {
    if let NameKey::Bytes(bytes) = key {
        return TextValue::decode(&mut Reader::new(bytes)).ok();
    }
    Some(match key.list() {
        [NameKey::Code(SAID_KNOWN), NameKey::Recorded(text)] => known_text(retitled(text)),
        [NameKey::Code(SAID_MISSING), NameKey::Recorded(why)] => TextValue::NotRecorded(reason(why)),
        [NameKey::Code(SAID_UNNAMED), NameKey::Recorded(fallback), NameKey::Recorded(why)] => unnamed_text(fallback, why),
        [NameKey::Code(SAID_LOOKED), NameKey::Spelling(key)] => facts.names.text(key),
        [NameKey::Code(SAID_LOOKED_WITH), NameKey::Spelling(key), NameKey::Recorded(arg)] => facts.names.text_with(key, &[("ARG", Arg::Text(arg))]),
        [NameKey::Code(SAID_GOT_OR), NameKey::Spelling(key), NameKey::Recorded(fallback)] => got_or(&facts.names, key, retitled(fallback)),
        [NameKey::Code(SAID_SCOPED), scoped] => facts.names.text_scoped(scoped, &facts.scripted)?,
        [NameKey::Code(SAID_COUNTRY), NameKey::Recorded(tag), NameKey::Hour(hour)] => {
            let [name, ..] = facts.identities.at(tag, *hour).cells();
            country_text(&name)
        }
        [NameKey::Code(SAID_APPENDED), base, target] => {
            let target = if target.code() == Some(NO_TARGET) { None } else { Some(said_text(facts, target)?) };
            append_target(said_text(facts, base)?, target)
        }
        _ => return None,
    })
}

fn category_art(cat_id: &str, name: &TextValue) -> Option<widget_data::Art> {
    game_model::power_spending::category_icon(cat_id).map(|icon| dataset::art::text_icon(icon, name.text().map_or(cat_id, Text::as_str)))
}

fn category_key(cat_id: &str, paint: Option<Paint>, name: &Said) -> NameKey {
    let paint = match paint {
        Some(Paint::Series(slot)) => NameKey::Id(u64::from(slot)),
        _ => NameKey::Code(NO_PAINT),
    };
    NameKey::List(vec![NameKey::Code(CATEGORY_KEY), recorded(cat_id), paint, name.key.clone()])
}

pub fn named(facts: &Facts, _: &str, key: Option<&NameKey>, _: i32) -> Option<Named> {
    let key = key?;
    if let [NameKey::Code(CATEGORY_KEY), NameKey::Recorded(cat_id), paint, name] = key.list() {
        let name = said_text(facts, name)?;
        let paint = paint.id().and_then(|slot| u8::try_from(slot).ok()).map_or(Cell::Empty, |slot| Cell::Paint(Paint::Series(slot)));
        let art = category_art(cat_id, &name).map_or(Cell::Empty, Cell::Art);
        return Some(Named::Cells(vec![Cell::Text(name), paint, art]));
    }
    Some(Named::Cells(vec![Cell::Text(said_text(facts, key)?), Cell::Empty, Cell::Empty]))
}

pub struct PowerSpending {
    currency: u8,
    names: Arc<Names>,
    scripted: Arc<Scripted>,
    definitions: Arc<Definitions>,
    fields: Fields,
    shown: Shown<RowId>,
    holders: BTreeMap<u32, HolderSpend>,
    dirty_meta: BTreeSet<u32>,
    dirty_cats: BTreeSet<(u32, String)>,
    dirty_kinds: BTreeSet<(u32, String, String)>,
    dirty_items: BTreeSet<(u32, String, Option<String>, (u64, u64))>,
    holders_tracking: bool,
    ordinal_meta: Kept<(u32, u32), ResolvedItem>,
    ruling_parties: HashMap<u32, BTreeMap<u32, String>>,
    dirty: BTreeSet<u32>,
    dirty_whole: BTreeSet<u32>,
    dirty_parts: HashMap<u32, Vec<(String, Option<String>, Option<(u64, u64)>)>>,
    removed: bool,
    refused: bool,
    rebuilding: bool,
    population: Option<Population>,
    told: Scalars,
    keyed: Keyed,
    cov_ready: bool,
    cov_slots: HashSet<u32>,
    covered_now: HashSet<u32>,
    cov_holding_ver: u64,
    cov_unplaced_base: u32,
    uncounted: Uncounted,
    focuses: Focuses,
    upkeep: OnceLock<Result<i64, String>>,
}

impl PowerSpending {
    pub fn new(currency: u8, names: Arc<Names>, scripted: Arc<Scripted>, definitions: Arc<Definitions>) -> Self {
        Self {
            currency,
            names,
            scripted,
            definitions,
            focuses: Focuses::new(national_focus::FIELDS.map(|f| fold::column(TableId::Focus, f))),
            upkeep: OnceLock::new(),
            fields: Fields::new(),
            shown: Shown::full(state_columns()),
            holders: BTreeMap::new(),
            dirty_meta: BTreeSet::new(),
            dirty_cats: BTreeSet::new(),
            dirty_kinds: BTreeSet::new(),
            dirty_items: BTreeSet::new(),
            holders_tracking: false,
            ordinal_meta: Kept::new(),
            ruling_parties: HashMap::new(),
            dirty: BTreeSet::new(),
            dirty_whole: BTreeSet::new(),
            dirty_parts: HashMap::new(),
            removed: false,
            refused: false,
            rebuilding: false,
            population: None,
            told: Scalars::default(),
            keyed: Keyed::default(),
            cov_ready: false,
            cov_slots: HashSet::new(),
            covered_now: HashSet::new(),
            cov_holding_ver: u64::MAX,
            cov_unplaced_base: 0,
            uncounted: Uncounted::new(),
        }
    }

    fn said_again(&mut self) {
        let holed: Vec<u32> = self
            .holders
            .iter()
            .filter(|(_, held)| [held.short.as_ref(), held.gained.reason.as_ref(), held.lost_at_cap.reason.as_ref()].into_iter().flatten().any(|hole| matches!(hole, Hole::From(_))))
            .map(|(&slot, _)| slot)
            .collect();
        self.dirty.extend(holed);
    }

    fn scalars(&self) -> Vec<u8> {
        handover::bytes(|w| {
            w.u8(CARRY_VERSION);
            w.bool(self.refused);
            w.opt(&self.focuses.updated(), |w, &hour| w.i64(i64::from(hour)));
        })
    }

    fn read_scalars(&mut self, bytes: &[u8]) -> Result<(), String> {
        let Some(&version) = bytes.first() else {
            return Err("power spending's fields are empty".to_owned());
        };
        if version != CARRY_VERSION {
            return Err(format!("The power spending carried state is version {version}; this build reads version {CARRY_VERSION}"));
        }
        let (refused, updated) = handover::read("power spending's fields", &bytes[1..], |r| Ok((r.bool()?, r.opt(hour_of)?)))?;
        self.refused = refused;
        self.focuses.resume(updated);
        Ok(())
    }

    fn upkeep(&self) -> &Result<i64, String> {
        self.upkeep.get_or_init(|| self.definitions.static_modifier(national_focus::UPKEEP_MODIFIER, national_focus::UPKEEP_EFFECT))
    }

    fn resolved(&mut self, at: &Hour<'_>, holder: u32, ordinal: u32) -> ResolvedItem {
        if let Some(cached) = self.ordinal_meta.get(&(holder, ordinal)) {
            return cached.clone();
        }
        let (fresh, cacheable) = self.resolve_item(at, holder, ordinal);
        if cacheable {
            self.ordinal_meta.insert((holder, ordinal), fresh.clone());
        }
        fresh
    }

    fn spend(&mut self, holder: u32, resolved: &ResolvedItem, charge: Option<i64>, unknown: bool, uncovered: bool, hour: i32) {
        self.holders.entry(holder).or_default().apply_spend(resolved, charge, unknown, uncovered, hour);
        let kind = resolved.kind.as_ref().filter(|_| resolved.item_key.is_some()).map(|(kind, _)| kind.as_str());
        self.mark_spent(holder, &resolved.category_id, kind, resolved.item_key);
    }

    fn pay_focus(&mut self, holder: u32, payment: FocusPayment, hour: i32) {
        match payment {
            FocusPayment::Returned { focus, amount } => self.refund_focus(holder, focus, i128::from(amount)),
            FocusPayment::Picked { resolved, charge, unknown, uncovered } => {
                self.spend(holder, &resolved, charge, unknown, uncovered, hour);
                if let (Some(Role::Pick(focus)), Some(item)) = (resolved.role, resolved.item_key) {
                    self.focuses.picked(holder, Pick { focus, item, paid: charge.map_or(0, i128::from) });
                }
            }
        }
    }

    fn returned_focuses(&mut self, at: &Hour<'_>) -> Vec<(u32, i64, FocusPayment)> {
        if self.currency != PowerCurrency::Political as u8 {
            return Vec::new();
        }
        let (links, tokens) = (at.input(LINKS), at.input(LEXICAL));
        let refunds = self.focuses.refunds(&at.input(CHANGES), self.fields.change);
        refunds
            .into_iter()
            .filter_map(|refund| {
                let holder = links.find(u128::from(refund.country)).and_then(|row| links.number(self.fields.link, row))? as u32;
                let token = match utf8_nonempty(Some(refund.focus.item_key.as_slice())).ok()? {
                    Some(token) => token.to_owned(),
                    None => self.lexical(&tokens, refund.focus.item_token?).ok()??,
                };
                Some((holder, refund.sequence, FocusPayment::Returned { focus: focus_id(&token), amount: refund.amount }))
            })
            .collect()
    }

    fn refund_focus(&mut self, holder: u32, focus: national_focus::Id, amount: i128) {
        let saved = self.focuses.dropped(holder, focus).map(|pick| (Some(national_focus::SAVED), pick.item, pick.paid));
        let mut left = amount;
        for (kind, item, paid) in saved.into_iter().chain([(None, RUNNING, amount)]) {
            let Some(spent) = self.holders.get_mut(&holder) else { return };
            let returned = spent.take_back(national_focus::CATEGORY, kind, item, left.min(paid));
            if returned > 0 {
                spent.gained.sum -= returned;
                left -= returned;
                self.mark_spent(holder, national_focus::CATEGORY, kind, Some(item));
            }
        }
    }

    fn touch_coverage(&mut self, slot: u32, change: impl FnOnce(&mut HolderSpend) -> bool) -> bool {
        let mut probe = self.holders.get(&slot).map_or_else(HolderSpend::default, HolderSpend::coverage);
        let changed = change(&mut probe);
        if !self.holders.get(&slot).is_some_and(|held| held.covers(&probe)) {
            let held = self.holders.entry(slot).or_default();
            held.seen_covered = probe.seen_covered;
            held.pending_reason = probe.pending_reason;
            held.short = probe.short;
            held.gained = probe.gained;
            held.lost_at_cap = probe.lost_at_cap;
            if self.holders_tracking {
                self.dirty_meta.insert(slot);
            }
        }
        changed
    }

    fn mark_spent(&mut self, slot: u32, category: &str, kind: Option<&str>, item: Option<(u64, u64)>) {
        let (category, kind) = (category.to_owned(), kind.map(str::to_owned));
        self.dirty_parts.entry(slot).or_default().push((category.clone(), kind.clone(), item));
        if !self.holders_tracking {
            return;
        }
        self.dirty_meta.insert(slot);
        self.dirty_cats.insert((slot, category.clone()));
        if let Some(ref kind) = kind {
            self.dirty_kinds.insert((slot, category.clone(), kind.clone()));
        }
        if let Some(item) = item {
            self.dirty_items.insert((slot, category, kind, item));
        }
    }

    fn export_holders(&self, out: &mut dyn FnMut(u128, &[u8])) -> bool {
        let mut w = Writer::default();
        for (&slot, holder) in &self.holders {
            w.bytes.clear();
            put_holder_meta(slot, holder, &mut w);
            out(handover::key(HOLDER_META, u128::from(slot)), w.bytes.as_slice());
            for (cat_id, cat) in &holder.categories {
                w.bytes.clear();
                put_cat_meta(slot, cat_id, cat, &mut w);
                out(cat_carry_key(slot, cat_id), w.bytes.as_slice());
                for (kind_id, kind) in &cat.kinds {
                    w.bytes.clear();
                    put_kind_meta(slot, cat_id, kind_id, kind, &mut w);
                    out(kind_carry_key(slot, cat_id, kind_id), w.bytes.as_slice());
                    for (&ik, item) in &kind.items {
                        w.bytes.clear();
                        put_item_rec(slot, cat_id, Some(kind_id), ik, item, &mut w);
                        out(item_carry_key(slot, cat_id, Some(kind_id), ik), w.bytes.as_slice());
                    }
                }
                for (&ik, item) in &cat.items {
                    w.bytes.clear();
                    put_item_rec(slot, cat_id, None, ik, item, &mut w);
                    out(item_carry_key(slot, cat_id, None, ik), w.bytes.as_slice());
                }
            }
        }
        true
    }

    fn import_holders(&mut self, records: &[(u128, Vec<u8>)]) -> Result<(), String> {
        if !self.holders.is_empty() {
            return Err("a kept map is handed over only into a freshly opened fold".to_owned());
        }
        for (_, record) in handover::of(records, HOLDER_META) {
            let (slot, value) = handover::read("power spending holder meta", record, holder_meta_of)?;
            if self.holders.contains_key(&slot) {
                return Err(format!("the handed-over power spending holds holder {slot:?} twice"));
            }
            self.holders.insert(slot, value);
        }
        for (_, record) in handover::of(records, CAT_META) {
            let (slot, cat_id, cat) = handover::read("power spending category meta", record, cat_meta_of)?;
            let holder = self.holders.entry(slot).or_default();
            if holder.categories.contains_key(&cat_id) {
                return Err(format!("the handed-over power spending holds category {cat_id} for holder {slot} twice"));
            }
            holder.categories.insert(cat_id, cat);
        }
        for (_, record) in handover::of(records, KIND_META) {
            let (slot, cat_id, kind_id, kind) = handover::read("power spending kind meta", record, kind_meta_of)?;
            let Some(cat) = self.holders.get_mut(&slot).and_then(|h| h.categories.get_mut(&cat_id)) else {
                return Err(format!("the handed-over power spending holds kind {kind_id} without category {cat_id} on holder {slot}"));
            };
            if cat.kinds.contains_key(&kind_id) {
                return Err(format!("the handed-over power spending holds kind {kind_id} for category {cat_id} on holder {slot} twice"));
            }
            cat.kinds.insert(kind_id, kind);
        }
        for (_, record) in handover::of(records, ITEM_REC) {
            let (slot, cat_id, kind_id, ik, item) = handover::read("power spending item record", record, item_rec_of)?;
            let Some(cat) = self.holders.get_mut(&slot).and_then(|h| h.categories.get_mut(&cat_id)) else {
                return Err(format!("the handed-over power spending holds item without category {cat_id} on holder {slot}"));
            };
            let target = match kind_id {
                Some(ref k) => match cat.kinds.get_mut(k) {
                    Some(kind) => &mut kind.items,
                    None => return Err(format!("the handed-over power spending holds item without kind {k} on holder {slot}")),
                },
                None => &mut cat.items,
            };
            if target.contains_key(&ik) {
                return Err(format!("the handed-over power spending holds item {ik:?} twice on holder {slot}"));
            }
            target.insert(ik, item);
        }
        self.dirty_meta.clear();
        self.dirty_cats.clear();
        self.dirty_kinds.clear();
        self.dirty_items.clear();
        self.holders_tracking = false;
        Ok(())
    }

    fn changed_holders(&mut self, out: &mut dyn FnMut(u128, Option<&[u8]>)) -> bool {
        if !self.holders_tracking {
            self.holders_tracking = true;
            self.dirty_meta.clear();
            self.dirty_cats.clear();
            self.dirty_kinds.clear();
            self.dirty_items.clear();
            return false;
        }
        if self.dirty_meta.is_empty() && self.dirty_cats.is_empty() && self.dirty_kinds.is_empty() && self.dirty_items.is_empty() {
            return true;
        }
        let mut w = Writer::default();
        for slot in std::mem::take(&mut self.dirty_meta) {
            let key = handover::key(HOLDER_META, u128::from(slot));
            match self.holders.get(&slot) {
                Some(holder) => {
                    w.bytes.clear();
                    put_holder_meta(slot, holder, &mut w);
                    out(key, Some(w.bytes.as_slice()));
                }
                None => out(key, None),
            }
        }
        for (slot, cat_id) in std::mem::take(&mut self.dirty_cats) {
            let key = cat_carry_key(slot, &cat_id);
            match self.holders.get(&slot).and_then(|h| h.categories.get(&cat_id)) {
                Some(cat) => {
                    w.bytes.clear();
                    put_cat_meta(slot, &cat_id, cat, &mut w);
                    out(key, Some(w.bytes.as_slice()));
                }
                None => out(key, None),
            }
        }
        for (slot, cat_id, kind_id) in std::mem::take(&mut self.dirty_kinds) {
            let key = kind_carry_key(slot, &cat_id, &kind_id);
            match self.holders.get(&slot).and_then(|h| h.categories.get(&cat_id)).and_then(|c| c.kinds.get(&kind_id)) {
                Some(kind) => {
                    w.bytes.clear();
                    put_kind_meta(slot, &cat_id, &kind_id, kind, &mut w);
                    out(key, Some(w.bytes.as_slice()));
                }
                None => out(key, None),
            }
        }
        for (slot, cat_id, kind_id, ik) in std::mem::take(&mut self.dirty_items) {
            let key = item_carry_key(slot, &cat_id, kind_id.as_deref(), ik);
            let found = self.holders.get(&slot).and_then(|h| h.categories.get(&cat_id)).and_then(|c| match kind_id.as_deref() {
                Some(k) => c.kinds.get(k).and_then(|kind| kind.items.get(&ik)),
                None => c.items.get(&ik),
            });
            match found {
                Some(item) => {
                    w.bytes.clear();
                    put_item_rec(slot, &cat_id, kind_id.as_deref(), ik, item, &mut w);
                    out(key, Some(w.bytes.as_slice()));
                }
                None => out(key, None),
            }
        }
        true
    }

    fn miss(&mut self, from: Option<i32>) {
        let missing: Vec<u32> = self.holders.iter().filter(|(_, held)| held.missing()).map(|(&slot, _)| slot).collect();
        for slot in missing {
            self.touch_coverage(slot, |hs| hs.record_spend_gap(MISSED, from) | hs.record_gain_gap(MISSED, from));
        }
    }

    fn follow_parties(&mut self, parties: &In<'_>) {
        if !parties.complete() {
            self.ruling_parties.clear();
            return;
        }
        if !parties.whole && !parties.moved && parties.quiet() {
            return;
        }
        let put = |map: &mut HashMap<u32, BTreeMap<u32, String>>, key: u128, token: Option<String>| {
            let country = (key >> 32) as u32;
            let party = key as u32;
            match token {
                Some(token) => {
                    map.entry(country).or_default().insert(party, token);
                }
                None => {
                    if let Some(entries) = map.get_mut(&country) {
                        entries.remove(&party);
                        if entries.is_empty() {
                            map.remove(&country);
                        }
                    }
                }
            }
        };
        let read_ruling = |slot: u32| {
            (parties.number(self.fields.party[0], slot).unwrap_or(0) != 0)
                .then(|| utf8_nonempty(parties.text(self.fields.party[1], slot)).ok().flatten().map(str::to_owned))
                .flatten()
        };
        if parties.whole || parties.moved {
            self.ruling_parties.clear();
            for (slot, key) in parties.rows() {
                if let Some(token) = read_ruling(slot) {
                    put(&mut self.ruling_parties, key, Some(token));
                }
            }
        } else {
            for &(_, key) in parties.deleted() {
                put(&mut self.ruling_parties, key, None);
            }
            for (slot, key) in parties.touched() {
                put(&mut self.ruling_parties, key, read_ruling(slot));
            }
        }
    }

    fn country_tag<'a>(&self, holders: &'a Holders, slot: u32) -> Option<&'a str> {
        match holders.holding().holder(slot)? {
            fold::Holder::One { tag, .. } => Some(tag),
            fold::Holder::Many(_) => None,
        }
    }

    fn country_appearance(&self, holders: &Holders, appearance: &In<'_>, slot: u32, tag: &str) -> (String, String, String) {
        for id in holders.holding().ids_of_slot(slot) {
            if let Some(row) = appearance.find(u128::from(id)) {
                let cosmetic = utf8_nonempty(appearance.text(self.fields.appearance[0], row)).ok().flatten().unwrap_or_default().to_owned();
                let name_tag = utf8_nonempty(appearance.text(self.fields.appearance[1], row)).ok().flatten().unwrap_or_default().to_owned();
                let original = appearance
                    .opaque::<Option<Vec<u8>>>(self.fields.appearance[2], row)
                    .and_then(Result::ok)
                    .flatten()
                    .and_then(|bytes| String::from_utf8(bytes).ok())
                    .filter(|text| !text.is_empty())
                    .unwrap_or_else(|| tag.to_owned());
                return (cosmetic, name_tag, original);
            }
        }
        (String::new(), String::new(), tag.to_owned())
    }

    fn ruling_group(&self, holders: &Holders, slot: u32) -> &str {
        for id in holders.holding().ids_of_slot(slot) {
            if let Some(token) = self.ruling_parties.get(&id).and_then(|entries| entries.values().next()) {
                return token.as_str();
            }
        }
        ""
    }

    fn prune(&mut self) {
        if std::mem::take(&mut self.removed) {
            let view = self.shown.view();
            let mut shown: HashSet<String> = HashSet::with_capacity(view.len());
            view.for_each_key(|k| {
                shown.insert(k.to_owned());
            });
            self.keyed.retain(|row| shown.contains(row));
        }
        self.keyed.settle();
    }

    fn refuse(&mut self, why: impl Into<widget_data::missing::Missing>) {
        let why: &widget_data::missing::Missing = &why.into();
        self.shown.clear();
        self.dirty.clear();
        self.dirty_whole.clear();
        self.dirty_parts.clear();
        self.removed = false;
        self.shown.populate(Population::default());
        self.shown.refuse(Some(widget_data::missing::Missing::from(why)));
        self.population = None;
        self.refused = true;
        self.keyed.clear();
    }

    fn lexical(&self, tokens: &In<'_>, token_id: u32) -> Result<Option<String>, String> {
        if !tokens.complete() {
            return Err(tokens.refusal().to_string());
        }
        let Some(slot) = tokens.find(u128::from(token_id)) else { return Ok(None) };
        match utf8_nonempty(tokens.text(self.fields.lexical, slot)) {
            Ok(text) => Ok(text.map(str::to_owned)),
            Err(why) => Err(why.to_owned()),
        }
    }

    fn target_name(&self, links: &In<'_>, holders: &Holders, raw_country: u32, hour: i32) -> Said {
        if !links.complete() {
            return Said::missing(&links.refusal());
        }
        let Some(link_slot) = links.find(u128::from(raw_country)) else {
            return Said::missing("The target country was not recorded");
        };
        let Some(canonical_slot) = links.number(self.fields.link, link_slot).map(|v| v as u32) else {
            return Said::missing("The target country was not recorded");
        };
        match holders.country(canonical_slot) {
            Some(country) => Said::country(country, hour),
            None => Said::missing("The target country was not held at this hour"),
        }
    }

    fn aim(&self, links: &In<'_>, holders: &Holders, cause: Option<PowerCause>, target: Option<u32>) -> Aim {
        match (cause, target) {
            (Some(PowerCause::Decision), _) => Aim::Untargeted,
            (Some(PowerCause::TargetedDecision), Some(raw)) if links.complete() => {
                let slot = links.find(u128::from(raw)).and_then(|row| links.number(self.fields.link, row)).map(|slot| slot as u32);
                Aim::Country(slot.filter(|&slot| holders.country(slot).is_some()))
            }
            _ => Aim::Unkept,
        }
    }

    fn character_name(&self, characters: &In<'_>, tokens: &In<'_>, char_id: u32, unnamed: &str) -> Said {
        if !characters.complete() {
            return Said::missing(&characters.refusal());
        }
        let Some(slot) = characters.find(u128::from(char_id)) else {
            return Said::unnamed(unnamed, "This character was not recorded");
        };
        match utf8_nonempty(characters.text(self.fields.character[0], slot)) {
            Ok(Some(saved)) => return Said::looked(&self.names, saved),
            Err(why) => return Said::missing(why),
            Ok(None) => {}
        }
        if let Some(token_id) = characters.number(self.fields.character[1], slot).and_then(|v| u32::try_from(v).ok()) {
            match self.lexical(tokens, token_id) {
                Ok(Some(script_token)) => return Said::looked(&self.names, &script_token),
                Ok(None) => {}
                Err(why) => return Said::missing(&why),
            }
        }
        Said::unnamed(unnamed, "This character's name was not recorded")
    }

    fn organisation_name(&self, orgs: &In<'_>, tokens: &In<'_>, reference: u64) -> Said {
        if !orgs.complete() {
            return Said::missing(&orgs.refusal());
        }
        let Some(slot) = orgs.find(u128::from(reference)) else {
            return Said::missing("Industrial organisation was not recorded");
        };
        match utf8_nonempty(orgs.text(self.fields.org[1], slot)) {
            Ok(Some(custom)) => return Said::known(custom),
            Err(why) => return Said::missing(why),
            Ok(None) => {}
        }
        if let Some(token_id) = orgs.number(self.fields.org[0], slot).map(|v| v as u32) {
            match self.lexical(tokens, token_id) {
                Ok(Some(literal)) => return Said::looked(&self.names, &literal),
                Ok(None) => {}
                Err(why) => return Said::missing(&why),
            }
        }
        Said::missing("Industrial organisation name was not recorded")
    }

    fn modifier_name(&self, modifiers: &In<'_>) -> Said {
        if !modifiers.complete() {
            return Said::missing(&modifiers.refusal());
        }
        let Some(slot) = modifiers.find(COST_MODIFIER_INDEX) else {
            return Said::missing("Daily cost modifier definition was not recorded");
        };
        let key = match utf8_nonempty(modifiers.text(self.fields.modifier[0], slot)) {
            Ok(Some(k)) => k,
            Ok(None) => return Said::missing("What this daily cost pays for was not recorded"),
            Err(why) => return Said::missing(why),
        };
        let arg = match utf8_nonempty(modifiers.text(self.fields.modifier[1], slot)) {
            Ok(arg) => arg,
            Err(why) => return Said::missing(why),
        };
        match arg {
            None => Said::looked(&self.names, key),
            Some(arg) => Said::looked_with(&self.names, key, arg),
        }
    }

    fn refined_category(&self, cause: Option<PowerCause>, token: Option<&str>) -> Option<(String, Said)> {
        if !matches!(cause, Some(PowerCause::Idea | PowerCause::Advisor | PowerCause::AdvisorRemoval)) {
            return None;
        }
        let idea = self.definitions.idea(token?).ok().flatten()?;
        if idea.law {
            return Some(("laws".to_owned(), Said::known("Laws")));
        }
        if cause != Some(PowerCause::Idea) {
            return None;
        }
        let category = self.definitions.idea_category(&idea.slot).ok().flatten()?;
        Some((format!("{}{category}", game_model::power_spending::IDEA_CATEGORY), Said::looked(&self.names, &category)))
    }

    fn kind(&self, cause: Option<PowerCause>, category_id: &str, token: Option<&str>, seat: Option<&str>, payer: (u32, i32)) -> Result<Option<(String, Said)>, String> {
        match (cause, category_id) {
            (Some(PowerCause::Decision | PowerCause::TargetedDecision | PowerCause::DecisionTimeout), "decisions") => {
                let token = token.ok_or("The decision was not recorded")?;
                let decision = self.definitions.decision(token)?.ok_or_else(|| "This decision is not in the recording's game content, so it is not grouped by category".to_owned())?;
                let (holder, hour) = payer;
                Ok(Some((format!("decision:{}", decision.category), Said::scoped(&self.names, &self.scripted, &decision.category, &TextScope::Occurrence(occurrence::country(Some(holder))), hour))))
            }
            (Some(PowerCause::Advisor | PowerCause::AdvisorRemoval), "advisors") => {
                let seat = match seat {
                    Some(seat) => seat.to_owned(),
                    None => {
                        let token = token.ok_or("The advisor's role was not recorded")?;
                        self.definitions.idea(token)?.ok_or_else(|| "This advisor role is not in the recording's game content, so it is not grouped by seat".to_owned())?.slot
                    }
                };
                let key = self.definitions.idea_category(&seat)?.unwrap_or(seat);
                Ok(Some((format!("advisor:{key}"), Said::looked(&self.names, &key))))
            }
            (Some(PowerCause::Focus), national_focus::CATEGORY) => Ok(Some((national_focus::SAVED.to_owned(), Said::known("Saved Days")))),
            _ => Ok(None),
        }
    }

    fn defined_name(&self, at: &Hour<'_>, holder: u32, cause: Option<PowerCause>, token: &str, aim: Aim) -> Option<Said> {
        let unnamed = |why: String| Said::missing(&why);
        let looked = |key: &str| Said::looked(&self.names, key);
        let holders = at.holders();
        let in_country = |key: &str, tag: &str| Said::scoped(&self.names, &self.scripted, key, &TextScope::Tag(Arc::from(tag)), at.hour);
        let appearance = at.input(APPEARANCE);
        let parties = at.input(PARTIES);
        match cause? {
            PowerCause::Focus => Some(match self.definitions.focus(token) {
                Ok(Some(focus)) => match self.country_tag(holders, holder) {
                    Some(tag) => in_country(&focus.name_key, tag),
                    None => looked(&focus.name_key),
                },
                Ok(None) => unnamed("This focus is not in the recording's game content".to_owned()),
                Err(why) => unnamed(why),
            }),
            PowerCause::Idea => {
                let Some(tag) = self.country_tag(holders, holder) else {
                    return Some(match self.definitions.idea(token) {
                        Ok(Some(idea)) if idea.name_key.is_some() => looked(idea.name_key.as_deref().unwrap_or(token)),
                        Ok(None) => unnamed("This idea is not in the recording's game content".to_owned()),
                        Ok(Some(_)) => unnamed("This idea's name depends on its country, which is not known at that hour".to_owned()),
                        Err(why) => unnamed(why),
                    });
                };
                if !appearance.complete() {
                    return Some(match self.definitions.idea(token) {
                        Ok(Some(idea)) if idea.name_key.is_some() => looked(idea.name_key.as_deref().unwrap_or(token)),
                        Ok(None) => unnamed("This idea is not in the recording's game content".to_owned()),
                        Ok(Some(_)) => unnamed("This idea's name depends on its country's look, which is not known at that hour".to_owned()),
                        Err(why) => unnamed(why),
                    });
                }
                let (cosmetic_tag, name_tag, original_or_own_tag) = self.country_appearance(holders, &appearance, holder, tag);
                let query = IdeaNameQuery {
                    token,
                    tag,
                    slot: holder,
                    cosmetic_tag: &cosmetic_tag,
                    name_tag: &name_tag,
                    original_or_own_tag: &original_or_own_tag,
                    civil_war: None,
                };
                Some(match self.definitions.idea_name(query) {
                    Ok(Some(IdeaName::Key(key))) => in_country(&key, tag),
                    Ok(Some(IdeaName::Generated(text))) => Said::known(&text),
                    Ok(None) => unnamed("This idea is not in the recording's game content".to_owned()),
                    Err(why) => unnamed(why),
                })
            }
            PowerCause::LeaderTrait => {
                let Some(tag) = self.country_tag(holders, holder) else {
                    return Some(unnamed("This trait's name depends on its country, which is not known at that hour".to_owned()));
                };
                Some(match self.definitions.leader_trait_name_key(token, tag) {
                    Ok(Some(key)) => in_country(&key, tag),
                    Ok(None) => unnamed("This trait is not in the recording's game content".to_owned()),
                    Err(why) => unnamed(why),
                })
            }
            PowerCause::Decision | PowerCause::TargetedDecision | PowerCause::DecisionTimeout => {
                let Some(tag) = self.country_tag(holders, holder) else {
                    return Some(unnamed("This decision's name depends on its country, which is not known at that hour".to_owned()));
                };
                if !appearance.complete() {
                    return Some(unnamed("This decision's name depends on its country's look, which is not known at that hour".to_owned()));
                }
                if !parties.complete() {
                    return Some(unnamed("This decision's name depends on the ruling party, which is not known at that hour".to_owned()));
                }
                let (cosmetic_tag, _, _) = self.country_appearance(holders, &appearance, holder, tag);
                let ruling_group = self.ruling_group(holders, holder);
                Some(match self.definitions.decision_name_key(token, tag, &cosmetic_tag, ruling_group) {
                    Ok(Some(key)) => {
                        let title = occurrence::decision_title(DecisionScope { actor: Some(holder), aim, highlights: feed_logs::highlights(&self.definitions, Some(token)) });
                        Said::scoped(&self.names, &self.scripted, &key, &TextScope::Occurrence(title), at.hour)
                    }
                    Ok(None) => unnamed("This decision is not in the recording's game content".to_owned()),
                    Err(why) => unnamed(why),
                })
            }
            _ => None,
        }
    }

    fn resolve_item(&self, at: &Hour<'_>, holder: u32, ordinal: u32) -> (ResolvedItem, bool) {
        let items = at.input(ITEMS);
        if !items.complete() {
            return (
                ResolvedItem {
                    category_id: OTHER_CATEGORY.to_owned(),
                    category_name: Said::known("Other Spending"),
                    category_paint: None,
                    kind: None,
                    item_key: None,
                    item_name: Said::missing(&items.refusal()),
                    note: Some(items.refusal().to_string()),
                    role: None,
                },
                false,
            );
        }
        let item_key_id = (u128::from(holder) << 32) | u128::from(ordinal);
        let Some(slot) = items.find(item_key_id) else {
            return (
                ResolvedItem {
                    category_id: OTHER_CATEGORY.to_owned(),
                    category_name: Said::known("Other Spending"),
                    category_paint: None,
                    kind: None,
                    item_key: None,
                    item_name: Said::missing(ITEM_ABSENT),
                    note: Some(ITEM_ABSENT.to_owned()),
                    role: None,
                },
                false,
            );
        };

        let kind = items.number(self.fields.item[0], slot).map_or(0, |v| v as u8);
        let cause_raw = items.number(self.fields.item[2], slot).map_or(0, |v| v as u16);
        let component = items.number(self.fields.item[3], slot).map(|v| v as u32);
        let charged = items.number(self.fields.item[4], slot) == Some(1);
        let item_token = items.number(self.fields.item[6], slot).map(|v| v as u32);
        let item_key_bytes = items.text(self.fields.item[7], slot);
        let character = items.number(self.fields.item[9], slot).map(|v| v as u32);
        let object_kind_raw = items.number(self.fields.item[10], slot).map_or(0, |v| v as u8);
        let object_reference = items.number(self.fields.item[11], slot).map(|v| v as u64);
        let target_country = items.number(self.fields.item[12], slot).map(|v| v as u32);

        let object_kind = PowerObjectKind::try_from(object_kind_raw).ok().unwrap_or(PowerObjectKind::None);
        let cause = PowerCause::try_from(cause_raw).ok();

        let (category_id, category_name, category_paint) = match cause {
            Some(PowerCause::DailyGain) if kind == PowerItemRow::COST => match component.and_then(|c| PowerDailyCostKind::try_from(c as u8).ok()) {
                Some(PowerDailyCostKind::MioResearch | PowerDailyCostKind::MioProduction) => {
                    ("organisationUpkeep".to_owned(), Said::known("Organisation Upkeep"), Some(Paint::Series(8)))
                }
                _ => ("dailyCosts".to_owned(), Said::known("Daily Costs"), Some(Paint::Series(7))),
            },
            Some(known_cause) => {
                let (id, fallback, slot_paint) = cause_category(known_cause);
                let loc_key = match id {
                    "diplomacy" => Some("TOPBAR_DIPLOMACY"),
                    "decisions" => Some("TOPBAR_DECISIONVIEW"),
                    _ => None,
                };
                let label = loc_key.map_or_else(|| Said::known(fallback), |key| Said::got_or(&self.names, key, fallback));
                let paint = (slot_paint < SERIES_SLOTS).then_some(Paint::Series(slot_paint));
                (id.to_owned(), label, paint)
            }
            None => (
                format!("unknown-cause:{cause_raw}"),
                Said::missing("This power spending cause is not supported by this app."),
                None,
            ),
        };

        if cause == Some(PowerCause::NotIdentified) {
            return (
                ResolvedItem {
                    category_id,
                    category_name,
                    category_paint,
                    kind: None,
                    item_key: None,
                    item_name: Said::missing("The cause of this spending was not recorded"),
                    note: Some("The cause of this spending was not recorded".to_owned()),
                    role: None,
                },
                true,
            );
        }

        if cause == Some(PowerCause::AbilityUpkeep) {
            return (
                ResolvedItem {
                    category_id,
                    category_name,
                    category_paint,
                    kind: None,
                    item_key: None,
                    item_name: Said::known("Ability Upkeep"),
                    note: None,
                    role: None,
                },
                true,
            );
        }

        let tokens = at.input(LEXICAL);
        let links = at.input(LINKS);
        let characters = at.input(CHARACTERS);
        let leaders = at.input(LEADERS);
        let orgs = at.input(ORGS);
        let modifiers = at.input(MODIFIERS);
        let holders = at.holders();

        let token_res: Result<Option<String>, String> = match utf8_nonempty(item_key_bytes) {
            Ok(Some(text)) => Ok(Some(text.to_owned())),
            Err(why) => Err(why.to_owned()),
            Ok(None) => match item_token {
                Some(id) => self.lexical(&tokens, id),
                None => Ok(None),
            },
        };

        let resolved_character = character.or_else(|| {
            (object_kind == PowerObjectKind::Leader)
                .then(|| {
                    if !leaders.complete() {
                        return None;
                    }
                    let leader_slot = leaders.find(u128::from(object_reference?))?;
                    leaders.number(self.fields.leader, leader_slot).map(|v| v as u32)
                })
                .flatten()
        });

        let target = target_country.map(|raw| self.target_name(&links, holders, raw, at.hour));
        let token = token_res.as_ref().ok().and_then(Option::as_deref);
        let (category_id, category_name) = self.refined_category(cause, token).unwrap_or((category_id, category_name));
        let seat = utf8_nonempty(items.text(self.fields.item[8], slot)).ok().flatten();
        let (grouped, kind_note) = match self.kind(cause, &category_id, token, seat, (holder, at.hour)) {
            Ok(grouped) => (grouped, None),
            Err(why) => (None, Some(why)),
        };

        let item_name = if self.currency == PowerCurrency::Command as u8 && cause == Some(PowerCause::DailyGain) {
            Said::known("Daily Deficit")
        } else if object_kind == PowerObjectKind::Organisation
            && let Some(reference) = object_reference
        {
            self.organisation_name(&orgs, &tokens, reference)
        } else if kind == PowerItemRow::COST && component == Some(PowerDailyCostKind::PoliticalPowerCostModifier as u32) {
            self.modifier_name(&modifiers)
        } else if matches!(
            cause,
            Some(
                PowerCause::Advisor
                    | PowerCause::AdvisorRemoval
                    | PowerCause::LeaderPromotion
                    | PowerCause::LeaderAssignment
                    | PowerCause::LeaderRecruitment
                    | PowerCause::ScientistRecruitment
                    | PowerCause::ScientistFaction
                    | PowerCause::OfficerUpgrade
                    | PowerCause::CaptainUpgrade
            )
        ) {
            match resolved_character {
                Some(char_id) => self.character_name(&characters, &tokens, char_id, unnamed_character(cause)),
                None => match &token_res {
                    Ok(Some(tok)) => Said::looked(&self.names, tok),
                    Ok(None) => Said::missing("What this was spent on was not recorded"),
                    Err(why) => Said::missing(why),
                },
            }
        } else if matches!(cause, Some(PowerCause::WarJustification | PowerCause::JoinWar)) {
            target.unwrap_or_else(|| Said::missing("Target country was not recorded"))
        } else if cause == Some(PowerCause::Diplomacy) {
            let base = if component == Some(PowerDailyCostKind::Relation as u32) {
                Said::looked(&self.names, "DIPLOMACY_IMPROVERELATION_TITLE")
            } else if let Ok(Some(key)) = utf8_nonempty(item_key_bytes) {
                if key.is_ascii() {
                    Said::looked(&self.names, &key.to_ascii_uppercase())
                } else {
                    Said::missing("This diplomatic action's name could not be read from the recording")
                }
            } else if charged && item_token == Some(FixedToken::ImproveRelationsRelation.id()) {
                let improve = FixedToken::ImproveRelationsRelation;
                match self.lexical(&at.input(LEXICAL), improve.id()) {
                    Ok(Some(spelling)) if improve.spells(spelling.as_bytes()) => {
                        Said::looked(&self.names, "DIPLOMACY_IMPROVERELATION")
                    }
                    Ok(_) => Said::missing(improve.mismatch()),
                    Err(why) => Said::missing(&why),
                }
            } else {
                Said::missing("This diplomatic action is not one the recording names")
            };
            base.appended(target)
        } else if cause == Some(PowerCause::AbilityActivation)
            && let Some(Ok(Some(key))) = token.map(|tok| self.definitions.ability_name_key(tok))
        {
            Said::looked(&self.names, &key)
        } else if let Some(name) = token.and_then(|tok| self.defined_name(at, holder, cause, tok, self.aim(&links, holders, cause, target_country))) {
            if matches!(cause, Some(PowerCause::Decision | PowerCause::TargetedDecision | PowerCause::DecisionTimeout)) {
                name.appended(target)
            } else {
                name
            }
        } else {
            let base = match &token_res {
                Ok(Some(tok)) => Said::looked(&self.names, tok),
                Ok(None) => target.clone().unwrap_or_else(|| Said::missing("What this was spent on was not recorded")),
                Err(why) => Said::missing(why),
            };
            if matches!(cause, Some(PowerCause::Decision | PowerCause::TargetedDecision | PowerCause::DecisionTimeout)) {
                base.appended(target)
            } else {
                base
            }
        };

        let mut h = Hasher128::new();
        h.str(&category_id);
        h.word(u64::from(kind));
        h.word(u64::from(cause_raw));
        h.opt(component.map(u64::from));
        h.word(u64::from(charged));
        match &token_res {
            Ok(Some(tok)) => h.str(tok),
            _ => h.opt(item_token.map(u64::from)),
        }
        h.opt(resolved_character.map(u64::from));
        h.word(u64::from(object_kind_raw));
        h.opt(object_reference);
        h.opt(target_country.map(u64::from));

        let role = match cause {
            Some(PowerCause::DailyGain) if kind == PowerItemRow::COST && component == Some(PowerDailyCostKind::PoliticalPowerCostModifier as u32) => Some(Role::Upkeep),
            Some(PowerCause::Focus) => Some(Role::Pick(focus_id(token.unwrap_or_default()))),
            _ => None,
        };
        let unpriced = (role == Some(Role::Upkeep)).then(|| self.upkeep().as_ref().err()).flatten();
        let note = kind_note.or_else(|| unpriced.map(|why| format!("How much of this a running focus costs is not known: {why}")));
        (ResolvedItem { category_id, category_name, category_paint, kind: grouped, item_key: Some(h.finish()), item_name, note, role }, true)
    }

    fn emit_whole(shown: &mut Shown<RowId>, slot: u32, country: &fold::Country, hs: &HolderSpend, short: Option<&str>, uncounted: &Uncounted) -> RowId {
        let owner = country.key.as_str();
        let owner_name = match &country.cells[0] {
            Cell::Text(text) => text.clone(),
            _ => TextValue::NotRecorded(reason("The recording holds no name for this country")),
        };
        let owner_paint = match &country.cells[1] {
            Cell::Paint(paint) => Some(*paint),
            _ => None,
        };
        let owner_art = match &country.cells[2] {
            Cell::Art(art) => Some(art.clone()),
            _ => None,
        };
        let blocked_reason = (!hs.seen_covered).then(|| hs.pending_reason.as_deref().unwrap_or(COVERAGE_NOT_RECORDED));
        let (whole_val, whole_comp) = match blocked_reason {
            Some(why) => (Value::NotRecorded(reason(why)), Some(known_text(why))),
            None => {
                let val = hs.total.value(short);
                let comp = if hs.categories.is_empty() && val == Value::Zero {
                    Some(known_text(NOTHING_SPENT))
                } else {
                    hs.total.reason_note(short).map(known_text)
                };
                (val, comp)
            }
        };
        let whole_row = Row { owner, parent: None, part: None, name: owner_name, paint: owner_paint, art: owner_art, value: whole_val, composition: whole_comp };
        let whole_key = whole_row.key();
        let mut whole_cells = whole_row.cells();
        whole_cells.push(Cell::Empty);
        whole_cells.push(Cell::Value(hs.gained.value(uncounted)));
        whole_cells.push(Cell::Value(hs.lost_at_cap.value(uncounted)));
        let whole_id = RowId::whole(slot);
        shown.set(whole_id, whole_key, whole_cells);
        whole_id
    }

    fn emit_category(shown: &mut Shown<RowId>, keyed: &mut Keyed, slot: u32, owner: &str, short: Option<&str>, cat_id: &str, cat: &CategorySpend) -> RowId {
        let comp_text = cat.note.as_deref().or_else(|| cat.acc.reason_note(short)).map(known_text);
        let art = category_art(cat_id, &cat.name.text);
        let cat_row = Row { owner, parent: None, part: Some(cat_id), name: cat.name.text.clone(), paint: cat.paint, art, value: cat.acc.value(short), composition: comp_text };
        let cat_key = cat_row.key();
        let mut cat_cells = cat_row.cells();
        cat_cells.push(Cell::Value(Value::known(Fixed::from(i64::from(cat.last)))));
        cat_cells.push(Cell::Empty);
        cat_cells.push(Cell::Empty);
        let row_id = RowId::category(slot, cat_id);
        keyed.set(&cat_key, category_key(cat_id, cat.paint, &cat.name));
        shown.set(row_id, cat_key, cat_cells);
        row_id
    }

    fn emit_kind(shown: &mut Shown<RowId>, keyed: &mut Keyed, slot: u32, owner: &str, short: Option<&str>, cat_id: &str, kind_id: &str, kind: &KindSpend) -> RowId {
        let kind_row = Row {
            owner,
            parent: Some(cat_id),
            part: Some(kind_id),
            name: kind.name.text.clone(),
            paint: None,
            art: None,
            value: kind.acc.value(short),
            composition: kind.acc.reason_note(short).map(known_text),
        };
        let kind_key = kind_row.key();
        let mut kind_cells = kind_row.cells();
        kind_cells.push(Cell::Value(Value::known(Fixed::from(i64::from(kind.last)))));
        kind_cells.push(Cell::Empty);
        kind_cells.push(Cell::Empty);
        let row_id = RowId::kind(slot, cat_id, kind_id);
        keyed.set(&kind_key, kind.name.key.clone());
        shown.set(row_id, kind_key, kind_cells);
        row_id
    }

    fn emit_item(shown: &mut Shown<RowId>, keyed: &mut Keyed, slot: u32, owner: &str, short: Option<&str>, cat_id: &str, parent: &str, item_key: (u64, u64), item: &ItemSpend) -> RowId {
        let part_str = format!("{:016x}{:016x}", item_key.0, item_key.1);
        let item_comp = item.note.as_deref().or_else(|| item.acc.reason_note(short)).map(known_text);
        let item_row = Row { owner, parent: Some(parent), part: Some(part_str.as_str()), name: item.name.text.clone(), paint: None, art: None, value: item.acc.value(short), composition: item_comp };
        let row_key = item_row.key();
        let mut item_cells = item_row.cells();
        item_cells.push(Cell::Value(Value::known(Fixed::from(i64::from(item.last)))));
        item_cells.push(Cell::Empty);
        item_cells.push(Cell::Empty);
        let row_id = RowId::item(slot, cat_id, item_key);
        keyed.set(&row_key, item.name.key.clone());
        shown.set(row_id, row_key, item_cells);
        row_id
    }

    fn sync_slot_partial(&mut self, slot: u32, parts: &[(String, Option<String>, Option<(u64, u64)>)], holders: &Holders) {
        let Some(country) = holders.country(slot) else {
            self.sync_slot(slot, holders);
            return;
        };
        let Some(hs) = self.holders.get(&slot) else {
            self.sync_slot(slot, holders);
            return;
        };
        let has_emitted = {
            let all = self.shown.ids_slice();
            let lo = all.partition_point(|id| id.0 < slot);
            lo < all.len() && all[lo].0 == slot
        };
        if !hs.seen_covered || !has_emitted {
            self.sync_slot(slot, holders);
            return;
        }
        let owner = country.key.as_str();
        let short = hs.short.as_ref().map(|hole| hole.text(&self.uncounted, MISSED));
        let short = short.as_deref();
        Self::emit_whole(&mut self.shown, slot, country, hs, short, &self.uncounted);
        for (cat_id, kind_id, item_key) in parts {
            let Some(cat) = hs.categories.get(cat_id) else { continue };
            Self::emit_category(&mut self.shown, &mut self.keyed, slot, owner, short, cat_id, cat);
            match (kind_id.as_deref(), *item_key) {
                (Some(kind_id), Some(key)) => {
                    if let Some(kind) = cat.kinds.get(kind_id) {
                        Self::emit_kind(&mut self.shown, &mut self.keyed, slot, owner, short, cat_id, kind_id, kind);
                        if let Some(item) = kind.items.get(&key) {
                            Self::emit_item(&mut self.shown, &mut self.keyed, slot, owner, short, cat_id, kind_id, key, item);
                        }
                    }
                }
                (_, Some(key)) => {
                    if let Some(item) = cat.items.get(&key) {
                        Self::emit_item(&mut self.shown, &mut self.keyed, slot, owner, short, cat_id, cat_id, key, item);
                    }
                }
                _ => {}
            }
        }
    }

    fn sync_slot(&mut self, slot: u32, holders: &Holders) {
        let old = {
            let all = self.shown.ids_slice();
            let lo = all.partition_point(|id| id.0 < slot);
            let hi = all.partition_point(|id| id.0 <= slot);
            all[lo..hi].to_vec()
        };
        let Some(country) = holders.country(slot) else {
            for id in old {
                self.shown.remove(id);
                self.removed = true;
            }
            return;
        };
        let Some(hs) = self.holders.get(&slot) else {
            for id in old {
                self.shown.remove(id);
                self.removed = true;
            }
            return;
        };

        let owner = country.key.as_str();
        let short = hs.short.as_ref().map(|hole| hole.text(&self.uncounted, MISSED));
        let short = short.as_deref();
        let mut next_ids: HashSet<RowId> = HashSet::new();
        next_ids.insert(Self::emit_whole(&mut self.shown, slot, country, hs, short, &self.uncounted));

        if hs.seen_covered {
            for (cat_id, cat) in &hs.categories {
                next_ids.insert(Self::emit_category(&mut self.shown, &mut self.keyed, slot, owner, short, cat_id, cat));
                for (kind_id, kind) in &cat.kinds {
                    next_ids.insert(Self::emit_kind(&mut self.shown, &mut self.keyed, slot, owner, short, cat_id, kind_id, kind));
                }
                let placed = cat.items.iter().map(|item| (cat_id.as_str(), item)).chain(cat.kinds.iter().flat_map(|(kind_id, kind)| kind.items.iter().map(move |item| (kind_id.as_str(), item))));
                for (parent, (&item_key, item)) in placed {
                    next_ids.insert(Self::emit_item(&mut self.shown, &mut self.keyed, slot, owner, short, cat_id, parent, item_key, item));
                }
            }
        }

        for id in old {
            if !next_ids.contains(&id) {
                self.shown.remove(id);
                self.removed = true;
            }
        }
    }
}

impl Fold for PowerSpending {
    fn hour(&mut self, at: &Hour<'_>) {
        let rebuilding = std::mem::take(&mut self.rebuilding);
        if at.fresh {
            self.ordinal_meta.clear();
            self.cov_ready = false;
        }
        let parties = at.input(PARTIES);
        self.follow_parties(&parties);
        let coverage = at.input(COV);
        let payments = at.input(PAYMENTS);
        let days = at.input(DAYS);
        let gains = at.input(GAINS);
        let holders = at.holders();
        if !rebuilding && self.currency == PowerCurrency::Political as u8 {
            self.focuses.follow(at.hour, &at.input(FOCUS));
        }
        if (!coverage.complete() || !payments.complete() || !days.complete() || !gains.complete()) && self.uncounted.missed(at.hour) {
            self.said_again();
        }

        if rebuilding {
            if !coverage.complete() {
                let why = coverage.refused("Political power spending is");
                self.refuse(&why);
                return;
            }
            let mut seen_this_hour: BTreeSet<u32> = BTreeSet::new();
            for (_, key) in coverage.rows() {
                seen_this_hour.insert(key as u32);
            }
            if payments.complete() {
                let rows = if payments.whole { payments.rows() } else { payments.touched() };
                for (row_slot, key) in rows {
                    let holder = (key >> 72) as u32;
                    let row_hour = (key >> 40) as u32 as i32;
                    let currency = ((key >> 32) & 0xff) as u8;
                    if row_hour == at.hour && currency == self.currency && payments.number(self.fields.pay[2], row_slot).unwrap_or(0) > 0 {
                        seen_this_hour.insert(holder);
                    }
                }
            }
            if days.complete() {
                let rows = if days.whole { days.rows() } else { days.touched() };
                for (row_slot, key) in rows {
                    let holder = (key >> 72) as u32;
                    let row_hour = (key >> 40) as u32 as i32;
                    let currency = ((key >> 32) & 0xff) as u8;
                    if row_hour != at.hour || currency != self.currency {
                        continue;
                    }
                    let count_days = days.number(self.fields.day[2], row_slot).unwrap_or(0);
                    let count_payments = days.number(self.fields.day[3], row_slot).unwrap_or(0);
                    let credits = days.number(self.fields.day[7], row_slot).unwrap_or(0);
                    if (count_days > 0 || count_payments > 0 || credits > 0) && !(count_payments <= 0 && credits > 0) {
                        seen_this_hour.insert(holder);
                    }
                }
            }
            if gains.complete() {
                let rows = if gains.whole { gains.rows() } else { gains.touched() };
                for (row_slot, key) in rows {
                    let holder = (key >> 72) as u32;
                    let row_hour = (key >> 40) as u32 as i32;
                    let currency = ((key >> 32) & 0xff) as u8;
                    if row_hour != at.hour || currency != self.currency {
                        continue;
                    }
                    let gained_raw = gains.number(self.fields.gain[0], row_slot);
                    let capped_raw = gains.number(self.fields.gain[1], row_slot);
                    let count_days = gains.number(self.fields.gain[2], row_slot).unwrap_or(0);
                    let unknown_days = gains.number(self.fields.gain[3], row_slot).unwrap_or(0);
                    let unmatched = gains.number(self.fields.gain[4], row_slot).unwrap_or(0);
                    if !(count_days <= 0 && unknown_days <= 0 && unmatched <= 0 && gained_raw == Some(0) && capped_raw == Some(0)) {
                        seen_this_hour.insert(holder);
                    }
                }
            }
            if let Some(why) = holders.holding().refused() {
                self.refuse(why);
                return;
            }
            self.refused = false;
            self.shown.refuse(None);
            let slots: Vec<u32> = self.holders.keys().copied().collect();
            for slot in slots {
                self.sync_slot(slot, holders);
            }
            let unplaced = seen_this_hour.iter().filter(|&&slot| holders.country(slot).is_none()).count() as u32;
            let unresolved = holders.holding().unresolved();
            let next_pop = Population {
                unplaced,
                refused: match (unplaced > 0, unresolved) {
                    (true, Some(why)) => Some(reason(&why)),
                    (true, None) => Some(reason(UNPLACED_WHY)),
                    (false, Some(why)) => Some(reason(&why)),
                    (false, None) => None,
                },
                ..Population::default()
            };
            self.population = Some(next_pop.clone());
            self.shown.populate(next_pop);
            return;
        }

        let gain_table_gap = (!gains.complete()).then(|| gains.refusal());

        if !coverage.complete() {
            self.cov_ready = false;
            let why = coverage.refused("Political power spending is");
            let slots: Vec<u32> = self.holders.keys().copied().collect();
            for slot in slots {
                self.touch_coverage(slot, |hs| {
                    hs.record_spend_gap(&why, Some(at.hour));
                    if let Some(ref gap) = gain_table_gap {
                        hs.record_gain_gap(gap, Some(at.hour));
                    }
                    true
                });
            }
            self.refuse(&why);
            return;
        }

        let spend_table_gap = if !payments.complete() {
            Some(payments.refusal())
        } else if !days.complete() {
            Some(days.refusal())
        } else {
            None
        };

        let holders_clean = holders.holding().refused().is_none()
            && !holders.whole()
            && !holders.renamed()
            && holders.changed().is_empty()
            && holders.holding().version() == self.cov_holding_ver;
        let fast_cov = self.cov_ready
            && !self.refused
            && coverage.quiet()
            && !coverage.whole
            && !coverage.moved
            && spend_table_gap.is_none()
            && gain_table_gap.is_none()
            && holders_clean;

        if fast_cov
            && payments.quiet()
            && !payments.whole
            && days.quiet()
            && !days.whole
            && gains.quiet()
            && !gains.whole
            && at.input(CHANGES).quiet()
            && self.dirty.is_empty()
            && self.dirty_whole.is_empty()
            && self.dirty_parts.is_empty()
        {
            return;
        }

        let mut extra_seen: HashSet<u32> = HashSet::new();
        let mut seen_this_hour: BTreeSet<u32> = BTreeSet::new();
        let mut covered_now_slow: BTreeSet<u32> = BTreeSet::new();

        if !fast_cov {
            let mut active_slots: BTreeSet<u32> = self.holders.keys().copied().collect();
            if holders.holding().refused().is_none() {
                active_slots.extend(holders.slots());
            }
            for (_, key) in coverage.rows() {
                let slot = key as u32;
                active_slots.insert(slot);
                seen_this_hour.insert(slot);
            }

            let cov_col = if self.currency == PowerCurrency::Political as u8 { self.fields.cov[0] } else { self.fields.cov[1] };

            for slot in active_slots {
                let held = holders.holding().refused().is_none() && holders.country(slot).is_some();
                let (mut covered, mut why, mut backlog) = match coverage.find(u128::from(slot)) {
                    Some(row_slot) => {
                        let ok = coverage.number(cov_col, row_slot) == Some(1);
                        if ok {
                            (true, None, false)
                        } else {
                            let code = coverage.number(self.fields.cov[2], row_slot).and_then(|c| usize::try_from(c).ok());
                            let extra = coverage.text(self.fields.cov[3], row_slot);
                            (false, Some(coverage_reason(code, extra)), code == Some(usize::from(PowerSpendCoverageRow::BACKLOG)))
                        }
                    }
                    None if !held && spend_table_gap.is_none() => continue,
                    None => (false, Some(COVERAGE_NOT_RECORDED.to_owned()), false),
                };
                let table_hole = spend_table_gap.is_some();
                if let Some(ref gap) = spend_table_gap {
                    covered = false;
                    why = Some(gap.clone().to_string());
                    backlog = false;
                }
                if covered {
                    covered_now_slow.insert(slot);
                }
                let dirty = self.touch_coverage(slot, |hs| {
                    let mut dirty = false;
                    if covered {
                        if !hs.seen_covered {
                            hs.seen_covered = true;
                            hs.pending_reason = None;
                            dirty = true;
                        }
                    } else if !(backlog && hs.seen_covered) && hs.record_spend_gap(why.as_deref().unwrap_or(COVERAGE_INCOMPLETE), table_hole.then_some(at.hour)) {
                        dirty = true;
                    }
                    if let Some(ref gap) = gain_table_gap {
                        if hs.record_gain_gap(gap, Some(at.hour)) {
                            dirty = true;
                        }
                    } else if covered && !hs.gained.seen {
                        hs.gained.seen = true;
                        hs.lost_at_cap.seen = true;
                        dirty = true;
                    }
                    dirty
                });
                if dirty {
                    self.dirty.insert(slot);
                }
            }

            if spend_table_gap.is_none() && gain_table_gap.is_none() && holders.holding().refused().is_none() {
                self.cov_slots.clear();
                self.cov_slots.extend(seen_this_hour.iter().copied());
                self.covered_now.clear();
                self.covered_now.extend(covered_now_slow.iter().copied());
                self.cov_holding_ver = holders.holding().version();
                self.cov_unplaced_base = seen_this_hour.iter().filter(|&&slot| holders.country(slot).is_none()).count() as u32;
                self.cov_ready = true;
            } else {
                self.cov_ready = false;
            }
        }

        let is_covered = |slot: u32, fast: bool, fast_set: &HashSet<u32>, slow_set: &BTreeSet<u32>| {
            if fast { fast_set.contains(&slot) } else { slow_set.contains(&slot) }
        };

        let mut focus_payments = self.returned_focuses(at);
        focus_payments.retain(|(holder, ..)| is_covered(*holder, fast_cov, &self.covered_now, &covered_now_slow));
        if payments.complete() && (payments.whole || !payments.quiet()) {
            let rows = if payments.whole { payments.rows() } else { payments.touched() };
            for (row_slot, key) in rows {
                let holder = (key >> 72) as u32;
                let row_hour = (key >> 40) as u32 as i32;
                let currency = ((key >> 32) & 0xff) as u8;
                if row_hour != at.hour || currency != self.currency {
                    continue;
                }
                let count_payments = payments.number(self.fields.pay[2], row_slot).unwrap_or(0);
                if count_payments <= 0 {
                    continue;
                }
                if fast_cov {
                    if !self.cov_slots.contains(&holder) {
                        extra_seen.insert(holder);
                    }
                } else {
                    seen_this_hour.insert(holder);
                }
                if !is_covered(holder, fast_cov, &self.covered_now, &covered_now_slow) {
                    if self.touch_coverage(holder, |hs| hs.record_spend_gap(COVERAGE_NOT_RECORDED, None)) {
                        self.dirty.insert(holder);
                    }
                    continue;
                }
                let Some(ordinal) = payments.number(self.fields.pay[0], row_slot).map(|v| v as u32) else {
                    continue;
                };
                let charge = payments.number(self.fields.pay[1], row_slot);
                let unknown = payments.number(self.fields.pay[3], row_slot).unwrap_or(0) > 0;
                let uncovered = payments.number(self.fields.pay[4], row_slot).unwrap_or(0) > 0;
                let resolved = self.resolved(at, holder, ordinal);
                if matches!(resolved.role, Some(Role::Pick(_))) {
                    let sequence = payments.number(self.fields.pay[6], row_slot).unwrap_or(0);
                    focus_payments.push((holder, sequence, FocusPayment::Picked { resolved: Box::new(resolved), charge, unknown, uncovered }));
                } else {
                    self.spend(holder, &resolved, charge, unknown, uncovered, at.hour);
                }
            }
        }

        focus_payments.sort_by_key(|&(holder, sequence, _)| (holder, sequence));
        for (holder, _, payment) in focus_payments {
            self.pay_focus(holder, payment, at.hour);
        }

        if days.complete() && (days.whole || !days.quiet()) {
            let rows = if days.whole { days.rows() } else { days.touched() };
            for (row_slot, key) in rows {
                let holder = (key >> 72) as u32;
                let row_hour = (key >> 40) as u32 as i32;
                let currency = ((key >> 32) & 0xff) as u8;
                if row_hour != at.hour || currency != self.currency {
                    continue;
                }
                let count_days = days.number(self.fields.day[2], row_slot).unwrap_or(0);
                let count_payments = days.number(self.fields.day[3], row_slot).unwrap_or(0);
                let credits = days.number(self.fields.day[7], row_slot).unwrap_or(0);
                if count_days <= 0 && count_payments <= 0 && credits <= 0 {
                    continue;
                }
                if count_payments <= 0 && credits > 0 {
                    continue;
                }
                if fast_cov {
                    if !self.cov_slots.contains(&holder) {
                        extra_seen.insert(holder);
                    }
                } else {
                    seen_this_hour.insert(holder);
                }
                if !is_covered(holder, fast_cov, &self.covered_now, &covered_now_slow) {
                    if self.touch_coverage(holder, |hs| hs.record_spend_gap(COVERAGE_NOT_RECORDED, None)) {
                        self.dirty.insert(holder);
                    }
                    continue;
                }
                let Some(ordinal) = days.number(self.fields.day[0], row_slot).map(|v| v as u32) else {
                    continue;
                };
                let charge = days.number(self.fields.day[4], row_slot);
                let unknown = days.number(self.fields.day[5], row_slot).unwrap_or(0) > 0;
                let uncovered = days.number(self.fields.day[6], row_slot).unwrap_or(0) > 0;
                let resolved = self.resolved(at, holder, ordinal);
                let running = charge.filter(|_| resolved.role == Some(Role::Upkeep) && !unknown).map_or(0, |charge| {
                    let day = days.number(self.fields.day[1], row_slot).and_then(|day| i32::try_from(day).ok());
                    let due = day.is_some_and(|day| self.focuses.charged(day, holders.holding().ids_of_slot(holder)));
                    if due { self.upkeep().as_ref().map_or(0, |&price| charge.min(price).max(0)) } else { 0 }
                });
                if running > 0 {
                    self.spend(holder, &running_item(), Some(running), false, uncovered, at.hour);
                }
                if running == 0 || charge.is_some_and(|charge| charge > running) {
                    self.spend(holder, &resolved, charge.map(|charge| charge - running), unknown, uncovered, at.hour);
                }
            }
        }

        if gains.complete() && (gains.whole || !gains.quiet()) {
            let rows = if gains.whole { gains.rows() } else { gains.touched() };
            for (row_slot, key) in rows {
                let holder = (key >> 72) as u32;
                let row_hour = (key >> 40) as u32 as i32;
                let currency = ((key >> 32) & 0xff) as u8;
                if row_hour != at.hour || currency != self.currency {
                    continue;
                }
                let gained_raw = gains.number(self.fields.gain[0], row_slot);
                let capped_raw = gains.number(self.fields.gain[1], row_slot);
                let count_days = gains.number(self.fields.gain[2], row_slot).unwrap_or(0);
                let unknown_days = gains.number(self.fields.gain[3], row_slot).unwrap_or(0);
                let unmatched = gains.number(self.fields.gain[4], row_slot).unwrap_or(0);
                if count_days <= 0 && unknown_days <= 0 && unmatched <= 0 && gained_raw == Some(0) && capped_raw == Some(0) {
                    continue;
                }
                if fast_cov {
                    if !self.cov_slots.contains(&holder) {
                        extra_seen.insert(holder);
                    }
                } else {
                    seen_this_hour.insert(holder);
                }
                let exact = unknown_days <= 0 && unmatched <= 0;
                self.touch_coverage(holder, |hs| {
                    hs.gained.add(gained_raw, exact, GAIN_NOT_RECORDED);
                    hs.lost_at_cap.add(capped_raw, exact, LOSS_NOT_RECORDED);
                    true
                });
                self.dirty_whole.insert(holder);
            }
        }

        if let Some(why) = holders.holding().refused() {
            self.cov_ready = false;
            self.refuse(why);
            return;
        }

        if self.refused || holders.whole() || holders.renamed() {
            self.refused = false;
            self.shown.refuse(None);
            self.dirty.extend(self.holders.keys().copied());
            let mut prev = None;
            for id in self.shown.ids_slice() {
                if prev != Some(id.0) {
                    self.dirty.insert(id.0);
                    prev = Some(id.0);
                }
            }
        } else {
            self.dirty.extend(holders.changed().iter().copied());
        }

        let dirty = std::mem::take(&mut self.dirty);
        let dirty_whole = std::mem::take(&mut self.dirty_whole);
        let mut dirty_parts = std::mem::take(&mut self.dirty_parts);
        for &slot in &dirty {
            dirty_parts.remove(&slot);
            self.sync_slot(slot, holders);
        }
        for (slot, parts) in &dirty_parts {
            self.sync_slot_partial(*slot, parts, holders);
        }
        for slot in dirty_whole {
            if !dirty.contains(&slot) && !dirty_parts.contains_key(&slot) {
                self.sync_slot_partial(slot, &[], holders);
            }
        }

        let unplaced = if fast_cov {
            if !extra_seen.is_empty() {
                self.cov_ready = false;
            }
            self.cov_unplaced_base + extra_seen.iter().filter(|&&slot| holders.country(slot).is_none()).count() as u32
        } else {
            seen_this_hour.iter().filter(|&&slot| holders.country(slot).is_none()).count() as u32
        };
        let unresolved = holders.holding().unresolved();
        let next_pop = Population {
            unplaced,
            refused: match (unplaced > 0, unresolved) {
                (true, Some(why)) => Some(reason(&why)),
                (true, None) => Some(reason(UNPLACED_WHY)),
                (false, Some(why)) => Some(reason(&why)),
                (false, None) => None,
            },
            ..Population::default()
        };
        if self.population.as_ref() != Some(&next_pop) {
            self.population = Some(next_pop.clone());
            self.shown.populate(next_pop);
        }
    }

    fn gap_at(&mut self, hour: i32, why: &str) {
        self.uncounted.gap(hour);
        self.focuses.forget();
        self.cov_ready = false;
        self.miss(Some(hour));
        self.ruling_parties.clear();
        self.refuse(why);
    }

    fn gap(&mut self, why: &str) {
        self.focuses.forget();
        self.cov_ready = false;
        self.miss(None);
        self.ruling_parties.clear();
        self.refuse(why);
    }

    fn takes_up_load_hour(&self) -> bool {
        true
    }

    fn joined(&mut self, seam: dataset::fold::Seam) {
        self.cov_ready = false;
        self.ordinal_meta.clear();
        self.uncounted.joined(seam);
        if seam.first <= seam.last && !seam.load_hour_taken_up() {
            self.uncounted.missed(seam.first);
            self.miss(Some(seam.first));
            self.said_again();
        } else if seam.missed() {
            self.focuses.forget();
            for hour in seam.last.saturating_add(1)..seam.first {
                self.uncounted.gap(hour);
            }
            self.miss(Some(seam.last.saturating_add(1)));
        }
    }

    fn take(&mut self, out: &mut Vec<u8>) -> bool {
        self.ordinal_meta.settle();
        self.uncounted.settle();
        self.focuses.settle();
        let taken = self.shown.take(out);
        self.prune();
        taken
    }

    fn take_changed(&mut self, out: &mut dataset::Changed) -> bool {
        self.ordinal_meta.settle();
        self.uncounted.settle();
        self.focuses.settle();
        let taken = self.shown.take_changed(out);
        self.prune();
        taken
    }

    fn settle(&mut self) -> bool {
        self.ordinal_meta.settle();
        self.uncounted.settle();
        self.focuses.settle();
        let settled = self.shown.settle();
        self.prune();
        settled
    }

    fn table(&self) -> &dyn dataset::ShownOut {
        &self.shown
    }

    fn table_mut(&mut self) -> &mut dyn dataset::ShownOut {
        &mut self.shown
    }

    fn export(&self, out: &mut dyn FnMut(u128, &[u8])) -> bool {
        out(handover::key(SCALARS, 0), self.scalars().as_slice());
        self.shown.export(handover::SHOWN, out)
            && self.export_holders(out)
            && self.ordinal_meta.export(ORDINALS, out, put_resolved)
            && self.uncounted.export(UNCOUNTED, out)
            && self.focuses.export(FOCUSES, out)
            && self.keyed.export(out)
    }

    fn import(&mut self, records: &[(u128, Vec<u8>)]) -> Result<(), String> {
        handover::claimed(records, &[SCALARS, handover::SHOWN, HOLDER_META, CAT_META, KIND_META, ITEM_REC, ORDINALS, UNCOUNTED, UNCOUNTED + 1, FOCUSES[0], FOCUSES[1], FOCUSES[2], handover::KEYS])?;
        let bytes = handover::scalars(records, SCALARS, "the power spending's loose fields are not one record")?;
        self.read_scalars(bytes)?;
        self.cov_ready = false;
        self.told.import();
        self.shown.import(handover::SHOWN, records)?;
        self.import_holders(records)?;
        self.ordinal_meta.import(ORDINALS, records, resolved_of)?;
        self.uncounted.import(UNCOUNTED, records)?;
        self.focuses.import(FOCUSES, records)?;
        self.keyed.import(records)
    }

    fn changed(&mut self, out: &mut dyn FnMut(u128, Option<&[u8]>)) -> bool {
        let scalars = self.told.changed(handover::key(SCALARS, 0), self.scalars(), out);
        let shown = self.shown.changed(handover::SHOWN, out);
        let holders = self.changed_holders(out);
        let ordinals = self.ordinal_meta.changed(ORDINALS, out, put_resolved);
        let uncounted = self.uncounted.changed(UNCOUNTED, out);
        let focuses = self.focuses.changed(FOCUSES, out);
        let keyed = self.keyed.changed(out);
        scalars && shown && holders && ordinals && uncounted && focuses && keyed
    }

    fn reach(&self) -> Option<u32> {
        Some(1)
    }

    fn export_kept(&self, out: &mut dyn FnMut(u128, &[u8])) -> bool {
        out(handover::key(SCALARS, 0), self.scalars().as_slice());
        self.export_holders(out) && self.ordinal_meta.export_by_key(ORDINALS, out, put_resolved) && self.uncounted.export_packed(UNCOUNTED, out) && self.focuses.export_by_key(FOCUSES, out)
    }

    fn import_kept(&mut self, records: &[(u128, Vec<u8>)]) -> Result<(), String> {
        handover::claimed(records, &[SCALARS, HOLDER_META, CAT_META, KIND_META, ITEM_REC, ORDINALS, UNCOUNTED, UNCOUNTED + 1, FOCUSES[0], FOCUSES[1], FOCUSES[2]])?;
        let bytes = handover::scalars(records, SCALARS, "the power spending's loose fields are not one record")?;
        self.read_scalars(bytes)?;
        self.cov_ready = false;
        self.told.import();
        self.import_holders(records)?;
        self.ordinal_meta.import_by_key(ORDINALS, records, resolved_of)?;
        self.uncounted.import_packed(UNCOUNTED, records)?;
        self.focuses.import_by_key(FOCUSES, records)?;
        self.rebuilding = true;
        Ok(())
    }

    fn changed_kept(&mut self, out: &mut dyn FnMut(u128, Option<&[u8]>)) -> bool {
        let scalars = self.told.changed(handover::key(SCALARS, 0), self.scalars(), out);
        let holders = self.changed_holders(out);
        let ordinals = self.ordinal_meta.changed_by_key(ORDINALS, out, put_resolved);
        let uncounted = self.uncounted.changed_packed(UNCOUNTED, out);
        let focuses = self.focuses.changed_by_key(FOCUSES, out);
        scalars && holders && ordinals && uncounted && focuses
    }

    fn keys(&self) -> Option<&Keyed> {
        Some(&self.keyed)
    }

    fn keys_mut(&mut self) -> Option<&mut Keyed> {
        Some(&mut self.keyed)
    }

    fn shed(&mut self) {
        self.shown.shrink_excess();
        self.dirty_parts.shrink_to_fit();
        self.ruling_parties.shrink_to_fit();
        self.cov_slots.shrink_to_fit();
        self.covered_now.shrink_to_fit();
    }
}
