use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use dataset::catalogue::PART;
use dataset::definitions::Definitions;
use dataset::fold::{self, Dataset, Facts, Fold, HOLDER_TABLES, Holders, Hour, In, Input, Seed, Stored};
use dataset::rows::{Population, reason};
use dataset::{ART, COMPOSITION, Cadence, CellKind, ColumnSpec, Descriptor, Instance, NAME, Names, PAINT, ParamSpec, Shape, Shown, State, TAG};
use game_model::naval_losses::{CONVOYS, SHIPS};
use replay_data::rows::{NavalLossTotalRow, SunkShipEntry, TableId};
use widget_core::model::{Cell, Column, Paint};
use widget_core::{Bound, Fixed, Format, TextValue, Value};

use crate::losses::{Count, FIELDS, Holder, LOST, LossTracker, NOT_COUNTING, PERIOD_PARAM, Period, SUNK_BY};

pub const ATTRIBUTION_PARAM: ParamSpec = ParamSpec {
    name: "attribution",
    choices: &["lost", "sunkBy"],
    default: "lost",
    meaning: "Whether to count ships and convoys the country lost (lost) or enemy ships and convoys it sank (sunkBy)",
};

pub const SHIP_PART_PREFIX: &str = "part:ship:";
pub const CONVOY_PART: &str = "part:convoys";

pub const BOTH_COL: ColumnSpec = ColumnSpec::new("both", CellKind::Value, "Ships and convoys in the selected attribution and period").label("Ships and convoys").unit("ships and convoys");
pub const SHIPS_COL: ColumnSpec = ColumnSpec::new("ships", CellKind::Value, "Ships in the selected attribution and period").label("Ships").unit("ships");
pub const CONVOYS_COL: ColumnSpec = ColumnSpec::new("convoys", CellKind::Value, "Convoys in the selected attribution and period").label("Convoys").unit("convoys");

pub static SUNK_CLASSES: Descriptor = Descriptor {
    name: "naval.sunk-classes",
    version: 1,
    title: "Naval losses by ship class",
    shape: Shape::Table,
    key: "The holder's tag and recorded slot (TAG#slot); one row per country with recorded naval loss totals at the hour",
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
            .unit("ships and convoys")
            .family(),
    ],
    cadence: Cadence::Hourly,
    content: true,
    params: &[ATTRIBUTION_PARAM, PERIOD_PARAM],
    missing: "The hour is refused while TagHolders or NavalLossTotals is not complete, or while neither ships nor convoys are being counted; a kind whose counting has not begun is not recorded with its reason, and so is the sum of both kinds; a country whose ship-class breakdown from SunkShips is absent, unreadable, incomplete, missing its month opening, or does not reconcile with its ship total keeps its totals and holds why in its composition cell; a class token without a recorded spelling stays separate; sinkings the game may have forgotten or could not list make the count a lower bound (at least that many)",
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
    seed: Seed::RunStart,
    series: false,
    open: |instance, facts| fold::lent(SunkClasses::new(instance, facts), facts, DATASET.inputs),
};

pub const UNAVAILABLE: &str = "Ship class name unavailable";
pub const NOT_RECONCILED: &str = "Ship class breakdown does not reconcile with the recorded ship loss total at this hour";
pub const MONTH_CLASSES_MISSING: &str = "The month's opening ship class counts were not recorded";

#[derive(Clone, Debug, PartialEq, Eq)]
struct ClassPart {
    key: String,
    label: String,
    order: Option<u32>,
    unresolved: bool,
}

fn sort_parts(parts: &mut [Arc<ClassPart>]) {
    parts.sort_by(|a, b| (a.unresolved, a.order.is_none(), a.order, &a.key).cmp(&(b.unresolved, b.order.is_none(), b.order, &b.key)));
}

fn localised_label(names: &Names, spelling: &str, canonical: &str) -> String {
    match names.get(spelling) {
        Ok(Some(name)) if !name.is_empty() => return name,
        _ => {}
    }
    if canonical != spelling
        && let Ok(Some(name)) = names.get(canonical)
        && !name.is_empty()
    {
        return name;
    }
    UNAVAILABLE.to_owned()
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

fn count_in(seen: &SeenShips, hash: u64, entry: &SunkShipEntry) -> u32 {
    seen.get(&hash)
        .and_then(|bucket| bucket.iter().find(|(held, _)| held == entry))
        .map_or(0, |(_, count)| *count)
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
    seen_ships: SeenShips,
    class_counts: HashMap<Holder, BTreeMap<u32, i64>>,
    opening_classes: HashMap<Holder, BTreeMap<u32, i64>>,
    opening_classes_ok: bool,
    last_sunk_ok: bool,
    sunk_unread: bool,
    sunk_decode_err: Option<String>,
    resolved: HashMap<u32, Arc<ClassPart>>,
    parts: Vec<Arc<ClassPart>>,
    index: HashMap<String, usize>,
    incomplete: BTreeMap<u32, Arc<str>>,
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
            seen_ships: HashMap::new(),
            class_counts: HashMap::new(),
            opening_classes: HashMap::new(),
            opening_classes_ok: false,
            last_sunk_ok: false,
            sunk_unread: false,
            sunk_decode_err: None,
            resolved: HashMap::new(),
            parts: Vec::new(),
            index: HashMap::new(),
            incomplete: BTreeMap::new(),
        };
        fold.shown = Shown::new(fold.columns());
        fold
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
            Column::new(CONVOY_PART, "Convoys")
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
                ClassPart { key: format!("ship:{canonical}"), label, order, unresolved: false }
            }
            None => ClassPart { key: format!("ship::token/{token}"), label: UNAVAILABLE.to_owned(), order: None, unresolved: true },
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
                Some(Err(e)) => Err(format!("Sunk ships list could not be decoded: {e}")),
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
            self.seen_ships = now;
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
                    let count = self.class_counts.entry((slot, NavalLossTotalRow::NONE)).or_default().entry(entry.class_token).or_insert(0);
                    *count = count.saturating_add(rise);
                } else {
                    for id in ids {
                        let count = self.class_counts.entry((slot, id)).or_default().entry(entry.class_token).or_insert(0);
                        *count = count.saturating_add(rise);
                    }
                }
                added = true;
            }
        }
        self.seen_ships = now;
        self.sunk_unread = false;
        added
    }

    fn period_tokens(&self, holder: Holder, hour: i32) -> Result<Vec<(u32, i64)>, &'static str> {
        match self.tracker.period() {
            Period::Running => Ok(self
                .class_counts
                .get(&holder)
                .into_iter()
                .flatten()
                .filter(|&(_, &n)| n != 0)
                .map(|(&token, &n)| (token, n))
                .collect()),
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
        let slots: BTreeSet<u32> = self.tracker.entries.keys().map(|&(slot, _)| slot).collect();
        let mut active_tokens: BTreeSet<u32> = BTreeSet::new();
        for slot in slots {
            let Some((id, _)) = self.tracker.active(holders, slot) else { continue };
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
            (None, true) => self.incomplete.values().next().map(|why| reason(why)),
            (None, false) => None,
        };
        pop
    }

    fn emit(&mut self, holders: &Holders, tokens: &In<'_>, hour: i32) {
        let slots: BTreeSet<u32> = self.tracker.entries.keys().map(|&(slot, _)| slot).chain(self.shown.ids()).collect();
        let groups = self.parts.len();
        for slot in slots {
            let row = self.tracker.active(holders, slot).map(|(id, entries)| (id, *entries)).zip(holders.country(slot).cloned());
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
                        self.incomplete.insert(slot, Arc::from(why.as_str()));
                        (Cell::Text(TextValue::NotRecorded(reason(why))), vec![Cell::Value(Value::NotRecorded(reason(why))); groups])
                    } else {
                        match self.period_tokens(holder, hour) {
                            Err(why) => {
                                self.incomplete.insert(slot, Arc::from(why));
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
                                    self.incomplete.insert(slot, Arc::from(NOT_RECONCILED));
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

    fn refuse(&mut self, why: &str) {
        self.shown.clear();
        self.parts.clear();
        self.index.clear();
        self.incomplete.clear();
        self.shown.reset(self.columns());
        self.shown.populate(Population::default());
        self.shown.refuse(Some(Arc::from(why)));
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
                self.opening_classes = self.class_counts.clone();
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
            changed = true;
        }
        let sunk_ok = self.ships_baselined && sunk_in.complete() && self.sunk_decode_err.is_none();
        let after = self.tracker.update_after(at.hour, totals_in.complete());
        if after.snapshotted_ships_now {
            self.opening_classes = self.class_counts.clone();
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
            .map(str::to_owned)
            .or_else(|| (!totals_in.complete()).then(|| format!("Naval losses are not known at this hour: {}", totals_in.refusal(TableId::NavalLossTotals))))
            .or_else(|| (!counting).then(|| NOT_COUNTING.to_owned()));
        if let Some(why) = why {
            if !self.refused || totals_in.moved || holders_in.moved || changed || self.shown.shown().missing.as_deref() != Some(why.as_str()) {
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
            .or_else(|| (!sunk_in.complete()).then(|| format!("Ship class breakdown is not known at this hour: {}", sunk_in.refusal(TableId::SunkShips))))
            .or_else(|| (!tokens_in.complete()).then(|| format!("Ship class names are not known at this hour: {}", tokens_in.refusal(TableId::LexicalTokens))));
        if mix_refused != self.mix_refused {
            self.mix_refused = mix_refused;
            changed = true;
        }

        if changed {
            let parts = self.part_set(held, &tokens_in, at.hour);
            if parts != self.parts {
                self.index = parts.iter().enumerate().map(|(i, p)| (p.key.clone(), i)).collect();
                self.parts = parts;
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
        self.shown.take(out)
    }


    fn settle(&mut self) -> bool {

        self.shown.settle()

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
