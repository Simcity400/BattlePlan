use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use dataset::fold::{self, Dataset, Facts, Fold, Holders, Hour, In, Input, Seed, Stored};
use dataset::handover::{self, Kept, Scalars};
use dataset::rows::{Population, reason};
use dataset::{ART, Cadence, CellKind, ColumnSpec, Descriptor, NAME, PAINT, Shape, Shown, TAG};
use game_model::war_overview::{self, LEND_LEASE_FACTORS, LEND_LEASE_SECTION, Ledger, LedgerGap};
use game_model::war_participation::{DeliveryHistory, Scores};
use replay_data::rows::TableId;
use widget_data::model::{Cell, CodecError, Column, Reader as WireReader, RowKey, Writer};
use widget_data::{Fixed, Format, Text, TextValue, Value};

use crate::casualty_totals::{number_of, one_record, put_why, why_of};
use crate::war_view::{self, Follow, Reader, Seen, War, WarId};

mod participation;
use participation::Factors;

pub const WAR: ColumnSpec = ColumnSpec::new(
    "war",
    CellKind::Text,
    "The war as the overview groups it from the recording client's viewpoint: the hour it was first grouped and its number among the wars first grouped that hour (hour.number); a war is followed from hour to hour through its war relations",
)
.label("War");
pub const SIDE: ColumnSpec = ColumnSpec::new("side", CellKind::Value, "0 for the viewpoint's side of the war, 1 for the opposing side").label("Side");
pub(crate) const ATTACKS: ColumnSpec = ColumnSpec::new("attacks", CellKind::Value, "1 when this side holds the instigator of the war relation the war is represented by, 0 when it defends").label("Attacking Side");
pub const PARTICIPANTS: ColumnSpec = ColumnSpec::new("participants", CellKind::Value, "How many countries take part in the war, both sides together").label("Participants");
pub const ACTIVE: ColumnSpec = ColumnSpec::new("active", CellKind::Value, "1 while the war is ongoing at this hour, 0 once it has ended and its last figures are carried").label("Active");
pub const AS_OF: ColumnSpec = ColumnSpec::new("as-of", CellKind::Value, "The game hour these figures were last recorded; equals the playhead hour while the war is active, and stays at its last active hour once ended").label("As Of");
pub const OUTSIDE: ColumnSpec = ColumnSpec::new("outside", CellKind::Value, "How many countries on the war's roster are outside the recorded contribution group").label("Outside Group");
pub const SLOT: ColumnSpec = ColumnSpec::new("slot", CellKind::Value, "The member country's canonical holder slot at the hour these figures were recorded").label("Slot");

pub(crate) const MEASURE_COLUMNS: [ColumnSpec; 12] = [
    ColumnSpec::new("participation", CellKind::Value, "The country's share of its side's war participation, as the game scores it").label("War Participation").decimals(5),
    ColumnSpec::new("equipment-damage", CellKind::Value, "War score for equipment destroyed, against the enemies the country fights in this war").label("Equipment Destroyed").decimals(5),
    ColumnSpec::new("occupation", CellKind::Value, "War score for territory occupied").label("Territory Occupied").decimals(5),
    ColumnSpec::new("air-damage", CellKind::Value, "War score for air damage").label("Air Damage").decimals(5),
    ColumnSpec::new("strategic-bombing", CellKind::Value, "War score for strategic bombing").label("Strategic Bombing").decimals(5),
    ColumnSpec::new("ship-damage", CellKind::Value, "War score for ships sunk").label("Naval Damage").decimals(5),
    ColumnSpec::new("convoy-damage", CellKind::Value, "War score for convoys sunk").label("Convoy Raiding").decimals(5),
    ColumnSpec::new("casualties", CellKind::Value, "War score for casualties inflicted").label("Casualties Inflicted").decimals(5),
    ColumnSpec::new("unknown-casualties", CellKind::Value, "War score for casualties inflicted that the game attributes to no single enemy").label("Unattributed Casualties").decimals(5),
    ColumnSpec::new("lend-lease-sent", CellKind::Value, "War score for lend-lease sent to allies the country is not at war with").label("Lend-Lease Sent").decimals(5),
    ColumnSpec::new("lend-lease-received", CellKind::Value, "War score for lend-lease received, negative as the game scores it").label("Lend-Lease Received").decimals(5),
    ColumnSpec::new("score", CellKind::Value, "The country's whole war score, never below zero").label("War Score").decimals(5),
];

pub const PARTICIPATION: usize = 0;
pub const EQUIPMENT_DAMAGE: usize = 1;
pub const OCCUPATION: usize = 2;
pub const AIR_DAMAGE: usize = 3;
pub const STRATEGIC_BOMBING: usize = 4;
pub(crate) const SHIP_DAMAGE: usize = 5;
pub(crate) const CONVOY_DAMAGE: usize = 6;
pub const CASUALTIES: usize = 7;
pub const UNKNOWN_CASUALTIES: usize = 8;
pub const LEND_LEASE_SENT: usize = 9;
pub const LEND_LEASE_RECEIVED: usize = 10;
pub const SCORE: usize = 11;

const ACTIVE_COL: usize = 8;
const AS_OF_COL: usize = 9;

pub(crate) static CONTRIBUTIONS: Descriptor = Descriptor {
    name: "wars.contributions",
    version: 2,
    title: "War contributions",
    shape: Shape::Table,
    key: "The war (hour.number, see the war column) and the member country's tag and slot (hour.number:TAG#slot); one row for every member of the group the game lists for each war the recording client's viewpoint has fought in this branch, carrying ended wars' last recorded figures with active = 0 and as-of at their last active hour",
    columns: &[
        NAME,
        PAINT,
        ART,
        TAG,
        WAR,
        SIDE,
        ATTACKS,
        PARTICIPANTS,
        ACTIVE,
        AS_OF,
        OUTSIDE,
        SLOT,
        MEASURE_COLUMNS[0],
        MEASURE_COLUMNS[1],
        MEASURE_COLUMNS[2],
        MEASURE_COLUMNS[3],
        MEASURE_COLUMNS[4],
        MEASURE_COLUMNS[5],
        MEASURE_COLUMNS[6],
        MEASURE_COLUMNS[7],
        MEASURE_COLUMNS[8],
        MEASURE_COLUMNS[9],
        MEASURE_COLUMNS[10],
        MEASURE_COLUMNS[11],
    ],
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "The hour is refused, naming why, while the war overview cannot be read (a war table not complete, an unresolved country, no viewpoint) or during a recording gap; a war whose sides match no group the game lists, or whose participation ledgers or lend-lease histories are not recorded or ambiguous, keeps its members with every measure not recorded and why; a side whose orientation the overview cannot name has its attacking side not recorded; the lend-lease factors come from the recording's own defines and are refused by name when absent; ended wars keep their last recorded figures with active = 0 and as-of at their last observed hour; a war seen again after a gap or a load is the war that held one of its war relations when last seen, as wars.participants follows it",
};

const PARTICIPATION_COLUMNS: [&str; 12] = [
    "first_country",
    "second_country",
    "equipment_damage",
    "province_capture",
    "air_damage",
    "strategic_bombing",
    "sunk_ships",
    "sunk_convoys",
    "casualties",
    "unknown_casualties",
    "lend_lease_sent",
    "lend_lease_received",
];
const HISTORY_COLUMNS: [&str; 4] = ["industry_sent", "fuel_sent", "industry_received", "fuel_received"];
const PARTICIPATION_INPUT: usize = war_view::FIRST_FREE;
const HISTORY_INPUT: usize = war_view::FIRST_FREE + 1;

pub const INPUTS: [Input; 11] = [
    war_view::INPUTS[0],
    war_view::INPUTS[1],
    war_view::INPUTS[2],
    war_view::INPUTS[3],
    war_view::INPUTS[4],
    war_view::INPUTS[5],
    war_view::INPUTS[6],
    war_view::INPUTS[7],
    war_view::INPUTS[8],
    Input { table: TableId::WarParticipation, columns: &PARTICIPATION_COLUMNS, keyed: false },
    Input { table: TableId::WarLendLeaseHistories, columns: &HISTORY_COLUMNS, keyed: false },
];

pub static DATASET: Dataset = Dataset {
    descriptor: &CONTRIBUTIONS,
    inputs: &INPUTS,
    stored: Stored::Form(dataset::form::Form::new(dataset::form::Shape::Points, dataset::form::Carry::None, dataset::form::Served::Hours)),
    seed: Seed::BranchStart,
    series: false,
    open: |_, facts| fold::lent(WarContributions::new(facts), facts, &INPUTS),
};

pub(crate) const NO_GROUP: &str = "No group the game lists matches this war's sides, so its contributions are not recorded";
pub(crate) const AMBIGUOUS_LEDGER: &str = "Which side each contribution went to is not clear in the recording";
pub(crate) const MISSING_LEDGER: &str = "Which side each contribution went to was not recorded";
pub(crate) const AMBIGUOUS_HISTORY: &str = "Which side each delivery went to is not clear in the recording";
pub(crate) const NO_ORIENTATION: &str = "Which side attacks in this war is not recorded";

pub fn factors(facts: &Facts) -> Result<Factors, String> {
    let [industry_given, fuel_given, industry_received, fuel_received] = LEND_LEASE_FACTORS;
    let factor = |name: &str| facts.definitions.define_fixed5(LEND_LEASE_SECTION, name).map_err(|_| "A lend-lease rule is not in the recording's game content".to_owned());
    Ok(Factors { industry_given: factor(industry_given)?, fuel_given: factor(fuel_given)?, industry_received: factor(industry_received)?, fuel_received: factor(fuel_received)? })
}

pub fn fixed5(raw: i64) -> Value {
    Fixed::new(i128::from(raw), 5).map_or_else(|_| Value::NotRecorded(reason("The recorded figure cannot be shown exactly")), Value::known)
}

pub(crate) fn integer<T: Into<i128>>(value: T) -> Cell {
    Cell::Value(Value::known(Fixed::integer(value.into())))
}

fn table_columns() -> Vec<Column> {
    let mut columns: Vec<Column> = [NAME, PAINT, ART, TAG, WAR, SIDE, ATTACKS, PARTICIPANTS, ACTIVE, AS_OF, OUTSIDE, SLOT].iter().map(|c| Column::new(c.key, c.label)).collect();
    columns.extend(MEASURE_COLUMNS.iter().map(|c| Column::new(c.key, c.label).format(Format::Integer)));
    columns
}

struct Inputs {
    ledgers: HashMap<(u32, u32), Option<Scores>>,
    histories: HashMap<(u32, u32), DeliveryHistory>,
}

pub(crate) struct WarContributions {
    shown: Shown<(u64, u32)>,
    reader: Reader,
    follow: Follow,
    active_wars: Kept<WarId, Vec<(u64, u32)>>,
    factors: Result<Factors, String>,
    participation: [usize; 12],
    history: [usize; 4],
    refused: Option<widget_data::missing::Missing>,
    listed: Option<Arc<Seen>>,
    told: Scalars,
}

const FIELDS_PART: u8 = handover::OWN;
const ACTIVE_PART: u8 = handover::OWN + 1;
const FOLLOW_PART: u8 = handover::OWN + 2;

fn put_rows(ids: &Vec<(u64, u32)>, w: &mut Writer) {
    w.list(ids, |w, &(war, slot)| {
        w.u64(war);
        w.u64(u64::from(slot));
    });
}

fn rows_of(r: &mut WireReader<'_>) -> Result<Vec<(u64, u32)>, CodecError> {
    r.list(|r| Ok((r.u64()?, number_of(r)?)))
}

impl WarContributions {
    pub fn new(facts: &Facts) -> Self {
        Self {
            shown: Shown::full(table_columns()),
            reader: Reader::default(),
            follow: Follow::default(),
            active_wars: Kept::new(),
            factors: factors(facts),
            participation: PARTICIPATION_COLUMNS.map(|name| fold::column(TableId::WarParticipation, name)),
            history: HISTORY_COLUMNS.map(|name| fold::column(TableId::WarLendLeaseHistories, name)),
            refused: None,
            listed: None,
            told: Scalars::default(),
        }
    }

    fn scalars(&self) -> Vec<u8> {
        handover::bytes(|w| put_why(&self.refused, w))
    }

    fn end_all_active(&mut self) {
        let inactive = integer(0);
        for (_, ids) in self.active_wars.iter() {
            for &id in ids {
                self.shown.set_cell(id, ACTIVE_COL, inactive.clone());
            }
        }
        self.active_wars.clear();
    }

    fn refuse(&mut self, why: impl Into<widget_data::missing::Missing>) {
        let why: &widget_data::missing::Missing = &why.into();
        if self.refused.as_ref() == Some(why) {
            return;
        }
        self.shown.populate(Population::default());
        self.shown.refuse(Some(widget_data::missing::Missing::from(why)));
        self.refused = Some(why.clone());
    }

    fn inputs(&self, at: &Hour<'_>) -> Result<Inputs, widget_data::missing::Missing> {
        let held = at.holders();
        let links = at.input(war_view::LINKS);
        let canonical = self.reader.canonical();
        let rows = at.input(PARTICIPATION_INPUT);
        if !rows.complete() {
            return Err(rows.refusal());
        }
        let n = |input: &In<'_>, column: usize, row: u32| input.number(column, row).ok_or(war_view::CELL_NOT_RECORDED);
        let p = self.participation;
        let mut ledgers: HashMap<(u32, u32), Option<Scores>> = HashMap::new();
        for (row, key) in rows.rows() {
            let (first, second, direction) = ((key >> 64) as u32, (key >> 32) as u32, key as u32);
            let (Ok(a), Ok(b)) = (war_view::resolve(&links, canonical, held, first), war_view::resolve(&links, canonical, held, second)) else { continue };
            let pair = match direction {
                0 => (a, b),
                1 => (b, a),
                _ => continue,
            };
            let scores = Scores {
                first: n(&rows, p[0], row)? as u32,
                second: n(&rows, p[1], row)? as u32,
                equipment_damage: n(&rows, p[2], row)?,
                province_capture: n(&rows, p[3], row)?,
                air_damage: n(&rows, p[4], row)?,
                strategic_bombing: n(&rows, p[5], row)?,
                sunk_ships: n(&rows, p[6], row)?,
                sunk_convoys: n(&rows, p[7], row)?,
                casualties: n(&rows, p[8], row)?,
                unknown_casualties: n(&rows, p[9], row)?,
                lend_lease_sent: n(&rows, p[10], row)?,
                lend_lease_received: n(&rows, p[11], row)?,
            };
            ledgers.entry(pair).and_modify(|held| *held = None).or_insert(Some(scores));
        }
        let deliveries = at.input(HISTORY_INPUT);
        if !deliveries.complete() {
            return Err(deliveries.refusal());
        }
        let h = self.history;
        let mut histories = HashMap::new();
        for (row, key) in deliveries.rows() {
            let slot = |raw: u32| war_view::resolve(&links, canonical, held, raw).map_err(|_| format!("Unresolved participation country {raw}"));
            let pair = (slot((key >> 32) as u32)?, slot(key as u32)?);
            let history = DeliveryHistory {
                industry_sent: n(&deliveries, h[0], row)?,
                fuel_sent: n(&deliveries, h[1], row)?,
                industry_received: n(&deliveries, h[2], row)?,
                fuel_received: n(&deliveries, h[3], row)?,
            };
            if histories.insert(pair, history).is_some() {
                return Err(AMBIGUOUS_HISTORY.into());
            }
        }
        Ok(Inputs { ledgers, histories })
    }

    fn side(&self, inputs: &Result<Inputs, widget_data::missing::Missing>, seen: &Seen, own: &[u32], opponents: &[u32]) -> Result<Vec<(Scores, i64)>, String> {
        let Inputs { ledgers, histories } = inputs.as_ref().map_err(Clone::clone)?;
        let factors = self.factors.as_ref().map_err(Clone::clone)?;
        let world = &seen.read.world;
        let ledger = |country: u32, opponent: u32| match ledgers.get(&(country, opponent)) {
            Some(Some(scores)) => Ledger::One(*scores),
            Some(None) => Ledger::Ambiguous,
            None => Ledger::Missing,
        };
        let history = |country: u32, ally: u32| histories.get(&(country, ally)).copied().unwrap_or_default();
        let scores = war_overview::score_side(own, opponents, |a, b| world.active(a, b), ledger, history, |ledgers, deliveries| participation::breakdown(ledgers, deliveries, *factors)).map_err(|gap| match gap {
            LedgerGap::Ambiguous => AMBIGUOUS_LEDGER.to_owned(),
            LedgerGap::Missing => MISSING_LEDGER.to_owned(),
        })?;
        let denominator = participation::share_denominator(scores.iter().map(|score| score.total(false)));
        Ok(scores.into_iter().map(|score| (score, participation::share_of(score.total(false), denominator))).collect())
    }

    fn rows(&mut self, seen: &Seen, inputs: &Result<Inputs, widget_data::missing::Missing>, held: &Holders, hour: i32) -> HashMap<WarId, Vec<(u64, u32)>> {
        let mut active = HashMap::with_capacity(seen.wars.len());
        for war in &seen.wars {
            let shown = war.shown.map(|g| &seen.groups[g].blob);
            let outside = match shown {
                Some(blob) => {
                    let in_group: HashSet<u32> = blob.first.iter().chain(&blob.second).copied().collect();
                    war.viewpoint.iter().chain(&war.opposing).copied().filter(|slot| !in_group.contains(slot)).collect::<HashSet<_>>().len()
                }
                None => 0,
            };
            let sides: [(&[u32], &[u32]); 2] = match shown {
                Some(blob) => [(blob.first.as_slice(), blob.second.as_slice()), (blob.second.as_slice(), blob.first.as_slice())],
                None => [(war.viewpoint.as_slice(), war.opposing.as_slice()), (war.opposing.as_slice(), war.viewpoint.as_slice())],
            };
            let mut ids = Vec::new();
            let mut seen_slots = HashSet::new();
            for (side, (own, opponents)) in sides.into_iter().enumerate() {
                let scored = if shown.is_some() { self.side(inputs, seen, own, opponents) } else { Err(NO_GROUP.to_owned()) };
                for (at, &slot) in own.iter().enumerate() {
                    if !seen_slots.insert(slot) {
                        continue;
                    }
                    let Some(country) = held.country(slot) else { continue };
                    let id = (war.id.rank(), slot);
                    let key = format!("{}:{}", war.id.text(), country.key.as_str());
                    let mut cells = Vec::with_capacity(24);
                    cells.extend(country.cells.iter().cloned());
                    cells.extend(identity_cells(war, side, hour, outside, slot));
                    match &scored {
                        Ok(scores) => cells.extend(measure_cells(scores[at])),
                        Err(why) => cells.extend((0..MEASURE_COLUMNS.len()).map(|_| Cell::Value(Value::NotRecorded(reason(why))))),
                    }
                    self.shown.set(id, RowKey::from(key.as_str()), cells);
                    ids.push(id);
                }
            }
            active.insert(war.id, ids);
        }
        active
    }
}

fn identity_cells(war: &War, side: usize, hour: i32, outside: usize, slot: u32) -> [Cell; 8] {
    let text = Text::new(war.id.text()).map_or_else(|_| TextValue::NotRecorded(reason("The war has no name")), TextValue::Known);
    let attacks = match war.viewpoint_attacks {
        Some(viewpoint) => Value::known(Fixed::integer(i128::from((side == 0) == viewpoint))),
        None => Value::NotRecorded(reason(NO_ORIENTATION)),
    };
    [
        Cell::Text(text),
        integer(side as i64),
        Cell::Value(attacks),
        integer(war.participants as i64),
        integer(1),
        integer(hour),
        integer(outside as i64),
        integer(slot),
    ]
}

fn measure_cells((s, share): (Scores, i64)) -> [Cell; 12] {
    [
        share,
        s.equipment_damage,
        s.province_capture,
        s.air_damage,
        s.strategic_bombing,
        s.sunk_ships,
        s.sunk_convoys,
        s.casualties,
        s.unknown_casualties,
        s.lend_lease_sent,
        s.lend_lease_received,
        s.total(false),
    ]
    .map(|raw| Cell::Value(fixed5(raw)))
}

impl Fold for WarContributions {
    fn hour(&mut self, at: &Hour<'_>) {
        if at.fresh {
            self.end_all_active();
        }
        let seen = match self.follow.step(&self.reader, at) {
            Ok(seen) => seen,
            Err(_) => {
                self.end_all_active();
                self.refuse("War contributions are not known at this hour".to_owned());
                return;
            }
        };
        if self.listed.as_ref().is_some_and(|listed| Arc::ptr_eq(listed, &seen)) && self.refused.is_none() && at.all_inputs_quiet() {
            let hour = integer(at.hour);
            for &id in self.active_wars.iter().flat_map(|(_, ids)| ids) {
                self.shown.set_cell(id, AS_OF_COL, hour.clone());
            }
            return;
        }
        let inputs = self.inputs(at);
        if self.refused.take().is_some() {
            self.shown.refuse(None);
        }
        let held = at.holders();
        let next_active = self.rows(&seen, &inputs, held, at.hour);
        let inactive = integer(0);
        for (war_id, old_ids) in self.active_wars.iter() {
            if let Some(current_ids) = next_active.get(war_id) {
                for &id in old_ids {
                    if !current_ids.contains(&id) {
                        self.shown.remove(id);
                    }
                }
            } else {
                for &id in old_ids {
                    self.shown.set_cell(id, ACTIVE_COL, inactive.clone());
                }
            }
        }
        self.active_wars.retain(|war_id, _| next_active.contains_key(war_id));
        for (war_id, ids) in next_active {
            if self.active_wars.get(&war_id) != Some(&ids) {
                self.active_wars.insert(war_id, ids);
            }
        }
        self.listed = Some(seen);
        self.shown.populate(Population { refused: held.holding().unresolved().map(|why| reason(&why)), unplaced: 0, breakdown: None });
    }

    fn gap(&mut self, why: &str) {
        self.end_all_active();
        self.refuse(why.to_owned());
    }

    fn take(&mut self, out: &mut Vec<u8>) -> bool {
        self.active_wars.settle();
        self.follow.settle();
        self.shown.take(out)
    }

    fn take_changed(&mut self, out: &mut dataset::Changed) -> bool {
        self.active_wars.settle();
        self.follow.settle();
        self.shown.take_changed(out)
    }

    fn settle(&mut self) -> bool {

        self.active_wars.settle();
        self.follow.settle();
        self.shown.settle()

    }

    fn table(&self) -> &dyn dataset::ShownOut {
        &self.shown
    }

    fn table_mut(&mut self) -> &mut dyn dataset::ShownOut {
        &mut self.shown
    }

    fn export(&self, out: &mut dyn FnMut(u128, &[u8])) -> bool {
        out(handover::key(FIELDS_PART, 0), self.scalars().as_slice());
        self.shown.export(handover::SHOWN, out) && self.active_wars.export(ACTIVE_PART, out, put_rows) && self.follow.export(FOLLOW_PART, out)
    }

    fn import(&mut self, records: &[(u128, Vec<u8>)]) -> Result<(), String> {
        let mut parts = vec![handover::SHOWN, FIELDS_PART, ACTIVE_PART];
        parts.extend(Follow::parts(FOLLOW_PART));
        handover::claimed(records, &parts)?;
        self.refused = one_record(records, FIELDS_PART, "war contributions' fields", why_of)?;
        self.listed = None;
        self.told.import();
        self.shown.import(handover::SHOWN, records)?;
        self.active_wars.import(ACTIVE_PART, records, rows_of)?;
        self.follow.import(FOLLOW_PART, records)
    }

    fn changed(&mut self, out: &mut dyn FnMut(u128, Option<&[u8]>)) -> bool {
        let scalars = self.told.changed(handover::key(FIELDS_PART, 0), self.scalars(), out);
        let shown = self.shown.changed(handover::SHOWN, out);
        let active = self.active_wars.changed(ACTIVE_PART, out, put_rows);
        let follow = self.follow.changed(FOLLOW_PART, out);
        scalars && shown && active && follow
    }
}
