use crate::{
    clock::qpc,
    naval_details::{air_hit, naval_hit},
    table_capture::{Arena, CaptureRows, grow_capacity},
    table_conversion::table,
};
use engine_allocation::{collect_vec, copy_vec, owned_vec, reserve_map, resize_default};
use engine_native_memory::{Memory, walk::Outcome};
use engine_native_naval::{
    naval_combat_air_hit,
    naval_combat_hit,
    naval_commander_inputs as commander,
    naval_ship_modifier_inputs as influence,
};
use engine_naval_history::{
    cnaval_combat_air_entry as plane, cnaval_combat_result_side as side,
    cnaval_combat_results as result, cnaval_combat_ship_entry as ship,
};
use replay_data::{rows, rows::TableId, rows::tables};
use replay_frame::frame::TableView;
use std::collections::HashMap;
use std::sync::{
    OnceLock,
    atomic::{AtomicU64, Ordering},
};

static REFUSED_ROWS: AtomicU64 = AtomicU64::new(0);
static FIRST_REFUSAL: OnceLock<&'static str> = OnceLock::new();

pub const N: usize = 1;
pub const TABLES: [TableId; N] = [TableId::NavalCombatResultDetails];

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub struct Capacities {
    results: usize,
    ships: usize,
    planes: usize,
    air: usize,
    hits: usize,
    sources: usize,
    terms: usize,
    commanders: usize,
    commander_timed_traits: usize,
}

collector_primitives::capacity_max!(Capacities {
    results,
    ships,
    planes,
    air,
    hits,
    sources,
    terms,
    commanders,
    commander_timed_traits,
});

impl Capacities {
    pub fn presize(
        &mut self,
        memory: &impl Memory,
        base: usize,
        state: usize,
    ) -> Result<(), &'static str> {
        let mut demand = [0usize; 9];
        let mut add = |lane: usize, count: usize| {
            demand[lane] = demand[lane]
                .checked_add(count)
                .ok_or("naval result storage demand overflow")?;
            Ok::<_, &'static str>(())
        };
        result::visit_sources(memory, base, state, |source| {
            add(0, 1)?;
            for offset in [result::FIRST_SIDE, result::SECOND_SIDE] {
                let side_pointer = source
                    .pointer
                    .checked_add(offset)
                    .ok_or("naval result storage side overflow")?;
                for air in [false, true] {
                    side::visit_entries(memory, base, side_pointer, air, |_, entry| {
                        add(if air { 2 } else { 1 }, 1)?;
                        for (index, offset) in (if air {
                            [0x40, 0x58, 0x70]
                        } else {
                            [0xd8, 0xf0, 0x108]
                        })
                        .into_iter()
                        .enumerate()
                        {
                            let at = entry
                                .checked_add(offset)
                                .ok_or("naval result hit demand overflow")?;
                            let array = engine_native_memory::cpdx_array::Array::read(memory, at, 8)
                                .ok_or("naval result hit demand invalid")?;
                            add(if index == 0 { 4 } else { 3 }, array.count as usize)?;
                        }
                        Ok(())
                    })?;
                }
                let field = |offset: usize| -> Result<u64, &'static str> {
                    engine_native_memory::read(
                        memory,
                        side_pointer
                            .checked_add(offset)
                            .ok_or("naval result storage address overflow")?,
                    )
                    .ok_or("naval result storage field unreadable")
                };
                let leader = field(0x50)?;
                let hq_leader = field(0x58)?;
                let mut hq_present = false;
                for handle in [leader, hq_leader] {
                    if handle == 0 {
                        continue;
                    }
                    add(7, 1)?;
                    if let Some(commander) =
                        engine_native_parts::creference_registry::resolve(memory, base, handle)?
                    {
                        hq_present |= handle == hq_leader;
                        let timed = engine_native_memory::cpdx_array::Array::read(
                            memory,
                            commander
                                .checked_add(engine_native::cunit_leader::TIMED_TRAIT_DATA)
                                .ok_or("naval result commander demand overflow")?,
                            engine_native::cunit_leader::TIMED_TRAIT_STRIDE,
                        )
                        .ok_or("naval result commander timed trait demand invalid")?;
                        add(8, timed.count as usize)?;
                    }
                }
                if hq_present {
                    let begin = usize::try_from(field(0x60)?)
                        .map_err(|_| "naval result HQ demand overflow")?;
                    let end = usize::try_from(field(0x68)?)
                        .map_err(|_| "naval result HQ demand overflow")?;
                    let bytes = end
                        .checked_sub(begin)
                        .ok_or("naval result HQ demand reversed")?;
                    if bytes % 8 != 0 || (bytes != 0 && begin == 0) {
                        return Err("naval result HQ demand invalid");
                    }
                    for index in 0..bytes / 8 {
                        let wrapper = engine_native_memory::read::<u64>(memory, begin + index * 8)
                            .ok_or("naval result HQ demand wrapper unreadable")?
                            as usize;
                        let [sources, terms] = influence::influence_demand(memory, base, wrapper)?;
                        add(5, sources)?;
                        add(6, terms)?;
                    }
                }
            }
            Ok(())
        })?;
        for (capacity, count) in [
            &mut self.results,
            &mut self.ships,
            &mut self.planes,
            &mut self.air,
            &mut self.hits,
            &mut self.sources,
            &mut self.terms,
            &mut self.commanders,
            &mut self.commander_timed_traits,
        ]
        .into_iter()
        .zip(demand)
        {
            grow_capacity(capacity, count);
        }
        Ok(())
    }
}
#[derive(Default, Clone, PartialEq, Eq)]
struct Side {
    details: side::DetailsRow,
    ships: [usize; 2],
    planes: [usize; 2],
    hq_modifiers: [usize; 2],
    commanders: [Option<usize>; 2],
}
#[derive(Default, Clone, PartialEq, Eq)]
struct Row {
    result: u64,
    sides: [Side; 2],
}

pub struct Captured {
    results: CaptureRows<Row>,
    ships: Arena<ship::DetailsRow>,
    planes: Arena<plane::DetailsRow>,
    air: Arena<naval_combat_air_hit::Row>,
    hits: Arena<naval_combat_hit::Row>,
    sources: Arena<influence::SourceRow>,
    terms: Arena<influence::ModifierTerm>,
    commanders: Arena<commander::Row>,
    commander_timed_traits: Arena<engine_native::cunit_leader::TimedTrait>,
    commander_keys: HashMap<u64, usize>,
    refused_rows: usize,
    first_refusal: Option<&'static str>,
}
impl Captured {
    pub fn vacant() -> Self {
        Self {
            results: CaptureRows::new(0),
            ships: Arena::new(0),
            planes: Arena::new(0),
            air: Arena::new(0),
            hits: Arena::new(0),
            sources: Arena::new(0),
            terms: Arena::new(0),
            commanders: Arena::new(0),
            commander_timed_traits: Arena::new(0),
            commander_keys: HashMap::default(),
            refused_rows: 0,
            first_refusal: None,
        }
    }

    pub fn with_capacities(c: &Capacities) -> Self {
        let mut commander_keys = HashMap::default();
        if reserve_map(&mut commander_keys, c.commanders).is_err() {
            return Self::vacant();
        }
        Self {
            results: CaptureRows::new(c.results),
            ships: Arena::new(c.ships),
            planes: Arena::new(c.planes),
            air: Arena::new(c.air),
            hits: Arena::new(c.hits),
            sources: Arena::new(c.sources),
            terms: Arena::new(c.terms),
            commanders: Arena::new(c.commanders),
            commander_timed_traits: Arena::new(c.commander_timed_traits),
            commander_keys,
            refused_rows: 0,
            first_refusal: None,
        }
    }
    pub fn reset(&mut self) {
        self.results.reset();
        self.ships.reset();
        self.planes.reset();
        self.air.reset();
        self.hits.reset();
        self.sources.reset();
        self.terms.reset();
        self.commanders.reset();
        self.commander_timed_traits.reset();
    }
    pub fn allocated_bytes(&self) -> usize {
        self.results.allocated_bytes()
            + self
                .ships
                .first
                .iter()
                .map(ship::DetailsRow::allocated_bytes)
                .sum::<usize>()
            + self
                .planes
                .first
                .iter()
                .map(plane::DetailsRow::allocated_bytes)
                .sum::<usize>()
            + self
                .hits
                .first
                .iter()
                .map(naval_combat_hit::Row::allocated_bytes)
                .sum::<usize>()
            + self
                .results
                .rows
                .iter()
                .flat_map(|row| &row.sides)
                .map(|side| side.details.hq_influences.capacity() * size_of::<u64>())
                .sum::<usize>()
            + self.ships.allocated_bytes()
            + self.planes.allocated_bytes()
            + self.air.allocated_bytes()
            + self.hits.allocated_bytes()
            + self.sources.allocated_bytes()
            + self.terms.allocated_bytes()
            + self.commanders.allocated_bytes()
            + self.commander_timed_traits.allocated_bytes()
            + self.commander_keys.capacity() * (size_of::<(u64, usize)>() + 1)
    }
    pub fn grow(&mut self, c: &mut Capacities) {
        c.results = c.results.max(self.results.outcome.len());
        c.ships = c.ships.max(self.ships.len);
        c.planes = c.planes.max(self.planes.len);
        c.air = c.air.max(self.air.len);
        c.hits = c.hits.max(self.hits.len);
        c.sources = c.sources.max(self.sources.len);
        c.terms = c.terms.max(self.terms.len);
        c.commanders = c.commanders.max(self.commanders.len);
        c.commander_timed_traits = c
            .commander_timed_traits
            .max(self.commander_timed_traits.len);
        self.commander_timed_traits
            .grow(&mut c.commander_timed_traits);
        self.results.grow(&mut c.results);
        if self.ships.first.len() < c.ships
            && resize_default(&mut self.ships.first, c.ships).is_err()
        {
            return;
        }
        if self.planes.first.len() < c.planes
            && resize_default(&mut self.planes.first, c.planes).is_err()
        {
            return;
        }
        if self.air.first.len() < c.air && resize_default(&mut self.air.first, c.air).is_err() {
            return;
        }
        if self.hits.first.len() < c.hits && resize_default(&mut self.hits.first, c.hits).is_err() {
            return;
        }
        if self.sources.first.len() < c.sources
            && resize_default(&mut self.sources.first, c.sources).is_err()
        {
            return;
        }
        if self.terms.first.len() < c.terms
            && resize_default(&mut self.terms.first, c.terms).is_err()
        {
            return;
        }
        if self.commanders.first.len() < c.commanders {
            let _ = resize_default(&mut self.commanders.first, c.commanders);
        }
    }
    fn pass(&mut self, memory: &impl Memory, base: usize, state: usize) -> Outcome {
        self.commander_keys.clear();
        self.refused_rows = 0;
        self.first_refusal = None;
        let mut pass = Pass {
            rows: &mut self.results.rows,
            ships: &mut self.ships.first,
            planes: &mut self.planes.first,
            air: &mut self.air.first,
            hits: &mut self.hits.first,
            sources: &mut self.sources.first,
            terms: &mut self.terms.first,
            commanders: &mut self.commanders.first,
            commander_timed_traits: &mut self.commander_timed_traits.first,
            commander_timed_traits_len: 0,
            commander_keys: &mut self.commander_keys,
            commanders_len: 0,
            commanders_required: 0,
            len: 0,
            lengths: [0; 6],
            required_arenas: [0; 6],
            refused_rows: &mut self.refused_rows,
            first_refusal: &mut self.first_refusal,
        };
        let census = result::visit_sources(memory, base, state, |source| {
            pass.visit(memory, base, source)
        });
        let outcome = match census {
            Err(reason) => Outcome::Unavailable { reason },
            Ok(_) => Outcome::Rows { len: pass.len },
        };
        let lengths = pass.lengths;
        let required = pass.required_arenas;
        let timed_length = pass.commander_timed_traits_len;
        self.commander_timed_traits.len = timed_length;
        self.commander_timed_traits.required = timed_length;
        let commander_length = pass.commanders_len;
        let commander_required = pass.commanders_required;
        self.commanders.len = commander_length;
        self.commanders.required = commander_required;
        for (index, arena) in [
            &mut self.ships.len,
            &mut self.planes.len,
            &mut self.air.len,
            &mut self.hits.len,
            &mut self.sources.len,
            &mut self.terms.len,
        ]
        .into_iter()
        .enumerate()
        {
            *arena = lengths[index];
        }
        for (index, arena) in [
            &mut self.ships.required,
            &mut self.planes.required,
            &mut self.air.required,
            &mut self.hits.required,
            &mut self.sources.required,
            &mut self.terms.required,
        ]
        .into_iter()
        .enumerate()
        {
            *arena = required[index];
        }
        outcome
    }
    pub fn capture(&mut self, memory: &impl Memory, base: usize, state: usize) -> [u64; N] {
        let _reads = crate::read_accounting::table(TABLES[0]);
        let started = qpc();
        self.results.outcome = self.pass(memory, base, state);
        REFUSED_ROWS.fetch_add(self.refused_rows as u64, Ordering::Relaxed);
        if let Some(reason) = self.first_refusal {
            let _ = FIRST_REFUSAL.set(reason);
        }
        [qpc().saturating_sub(started).max(0) as u64]
    }
    pub fn outcomes(&self) -> [Outcome; N] {
        [self.results.outcome]
    }
    pub fn tables(&self) -> [TableView; N] {
        [table::<tables::NavalCombatResultDetails, _>(
            self.outcomes()[0],
            &self.results.rows,
            |r| rows::NavalCombatResultDetailsRow {
                result: r.result,
                sides: r.sides.each_ref().map(|s| rows::NavalResultSideDetails {
                    leader: s.details.leader,
                    hq_leader: s.details.hq_leader,
                    hq_influences: owned_vec(copy_vec(&s.details.hq_influences)),
                    commander_context: s.commanders[0]
                        .filter(|index| self.commanders.first[*index].commander != 0)
                        .map(|index| {
                            super::naval_details::commander_inputs(
                                &self.commanders.first[index],
                                &self.commander_timed_traits.first,
                            )
                        }),
                    hq_commander_context: s.commanders[1]
                        .filter(|index| self.commanders.first[*index].commander != 0)
                        .map(|index| {
                            super::naval_details::commander_inputs(
                                &self.commanders.first[index],
                                &self.commander_timed_traits.first,
                            )
                        }),
                    hq_modifiers: owned_vec(collect_vec(
                        range(&self.sources.first, s.hq_modifiers).iter().map(|v| {
                            rows::NavalShipModifierSource {
                                scope: v.scope,
                                index: v.index,
                                selector: v.selector,
                                reference: v.reference,
                                weights: v.weights,
                                movement: v.movement,
                                dynamic_keys: v.dynamic_keys,
                                terms: owned_vec(collect_vec(
                                    range(&self.terms.first, v.terms).iter().map(|t| {
                                        rows::NavalShipModifierTerm {
                                            key: t.key,
                                            raw: t.raw,
                                            metadata_flags: t.metadata_flags,
                                            feature_selector: t.feature_selector,
                                        }
                                    }),
                                )),
                            }
                        }),
                    )),
                    ships: owned_vec(collect_vec(range(&self.ships.first, s.ships).iter().map(
                        |r| rows::NavalResultShip {
                            member: r.member,
                            owner: r.owner,
                            subunit_index: r.subunit_index,
                            formation_type: r.formation_type,
                            build_cost_ic: r.build_cost_ic,
                            strength_ratio: r.strength_ratio,
                            pride: r.pride,
                            is_convoy: r.is_convoy,
                            name: owned_vec(copy_vec(r.name.as_bytes())),
                            type_name: owned_vec(copy_vec(r.type_name.as_bytes())),
                            sprite: owned_vec(copy_vec(r.sprite.as_bytes())),
                            sunk_by: owned_vec(copy_vec(r.sunk_by.as_bytes())),
                            variant: r.variant,
                            convoy_client: r.convoy_client,
                            convoy_index: r.convoy_index,
                            naval_hits: owned_vec(collect_vec(
                                range(&self.hits.first, r.naval_hits).iter().map(naval_hit),
                            )),
                            air_hits: r.air_hits.map(|span| {
                                owned_vec(collect_vec(
                                    range(&self.air.first, span).iter().map(air_hit),
                                ))
                            }),
                        },
                    ))),
                    planes: owned_vec(collect_vec(range(&self.planes.first, s.planes).iter().map(
                        |r| rows::NavalResultPlane {
                            variant: r.variant,
                            variant_summary_inputs: r.variant_summary_inputs,
                            initial_planes: r.initial_planes,
                            current_planes: r.current_planes,
                            lost_planes: r.lost_planes,
                            country: r.country,
                            name: owned_vec(copy_vec(r.name.as_bytes())),
                            naval_hits: owned_vec(collect_vec(
                                range(&self.hits.first, r.naval_hits).iter().map(naval_hit),
                            )),
                            air_hits: r.air_hits.map(|span| {
                                owned_vec(collect_vec(
                                    range(&self.air.first, span).iter().map(air_hit),
                                ))
                            }),
                        },
                    ))),
                }),
            },
        )]
    }
}

struct Pass<'a> {
    rows: &'a mut Vec<Row>,
    ships: &'a mut Vec<ship::DetailsRow>,
    planes: &'a mut Vec<plane::DetailsRow>,
    air: &'a mut Vec<naval_combat_air_hit::Row>,
    hits: &'a mut Vec<naval_combat_hit::Row>,
    sources: &'a mut Vec<influence::SourceRow>,
    terms: &'a mut Vec<influence::ModifierTerm>,
    commanders: &'a mut Vec<commander::Row>,
    commander_timed_traits: &'a mut Vec<engine_native::cunit_leader::TimedTrait>,
    commander_timed_traits_len: usize,
    commander_keys: &'a mut HashMap<u64, usize>,
    commanders_len: usize,
    commanders_required: usize,
    len: usize,
    lengths: [usize; 6],
    required_arenas: [usize; 6],
    refused_rows: &'a mut usize,
    first_refusal: &'a mut Option<&'static str>,
}
impl Pass<'_> {
    fn refuse_hq(&mut self, reason: &'static str, lengths: [usize; 6], required: [usize; 6]) {
        *self.refused_rows += 1;
        self.first_refusal.get_or_insert(reason);
        self.lengths = lengths;
        self.required_arenas = required;
    }
    fn commander(
        &mut self,
        memory: &impl Memory,
        base: usize,
        handle: u64,
    ) -> Result<Option<usize>, &'static str> {
        if handle == 0 {
            return Ok(None);
        }
        if let Some(&index) = self.commander_keys.get(&handle) {
            return Ok(Some(index));
        }
        let index = self.commanders_required;
        let end = index
            .checked_add(1)
            .ok_or("naval result commander demand overflow")?;
        reserve_map(self.commander_keys, 1).map_err(|_| "collector allocation failed")?;
        self.commander_keys.insert(handle, index);
        self.commanders_required = end;
        ensure(self.commanders, end)?;
        self.commanders[index] =
            if engine_native_parts::creference_registry::resolve(memory, base, handle)?.is_some() {
                commander::capture(
                    memory,
                    base,
                    handle,
                    self.commander_timed_traits,
                    &mut self.commander_timed_traits_len,
                )?
            } else {
                commander::Row::default()
            };
        self.commanders_len = end;
        Ok(Some(index))
    }
    fn visit(
        &mut self,
        memory: &impl Memory,
        base: usize,
        source: result::Source,
    ) -> Result<(), &'static str> {
        let original_lengths = self.lengths;
        let original_required = self.required_arenas;
        ensure(
            self.rows,
            self.len
                .checked_add(1)
                .ok_or("naval result row count overflow")?,
        )?;
        let mut row = Row {
            result: source.id,
            ..Row::default()
        };
        for (side_index, offset) in [result::FIRST_SIDE, result::SECOND_SIDE]
            .into_iter()
            .enumerate()
        {
            let pointer = source
                .pointer
                .checked_add(offset)
                .ok_or("naval result detail side overflow")?;
            let mut s = Side {
                ships: [self.lengths[0], 0],
                planes: [self.lengths[1], 0],
                ..Side::default()
            };
            s.details = match side::capture_details(memory, base, pointer) {
                Ok(details) => details,
                Err(reason) if reason.starts_with("naval result HQ") => {
                    self.refuse_hq(reason, original_lengths, original_required);
                    return Ok(());
                }
                Err(reason) => return Err(reason),
            };
            let mut lengths = [self.lengths[4], self.lengths[5]];
            let mut required = [self.required_arenas[4], self.required_arenas[5]];
            let mut influences = influence::InfluenceBuffers {
                sources: self.sources,
                terms: self.terms,
                lengths: &mut lengths,
                required: &mut required,
            };
            let captured = side::capture_influences(memory, base, pointer, &mut influences);
            self.lengths[4..6].copy_from_slice(&lengths);
            self.required_arenas[4..6].copy_from_slice(&required);
            s.hq_modifiers = match captured {
                Ok(span) => span,
                Err(reason) if reason != "collector allocation failed" => {
                    self.refuse_hq(reason, original_lengths, original_required);
                    return Ok(());
                }
                Err(reason) => return Err(reason),
            };
            s.commanders = [
                self.commander(memory, base, s.details.leader)?,
                self.commander(memory, base, s.details.hq_leader)?,
            ];
            side::visit_entries(memory, base, pointer, false, |_, entry| {
                self.required_arenas[0] = self.required_arenas[0]
                    .checked_add(1)
                    .ok_or("naval result ship count overflow")?;
                ensure(self.ships, self.required_arenas[0])?;
                let handle = engine_native_memory::read(
                    memory,
                    entry
                        .checked_add(ship::HANDLE)
                        .ok_or("naval result ship handle overflow")?,
                )
                .ok_or("naval result ship handle unreadable")?;
                let mut buffers = ship::HitBuffers {
                    air_hits: self.air,
                    naval_hits: self.hits,
                    lengths: [self.lengths[2], self.lengths[3]],
                    required: [self.required_arenas[2], self.required_arenas[3]],
                };
                let captured = ship::capture_details(memory, base, entry, handle, &mut buffers);
                self.lengths[2..4].copy_from_slice(&buffers.lengths);
                self.required_arenas[2..4].copy_from_slice(&buffers.required);
                self.ships[self.lengths[0]] = captured?;
                self.lengths[0] += 1;
                s.ships[1] += 1;
                Ok(())
            })?;
            side::visit_entries(memory, base, pointer, true, |_, entry| {
                self.required_arenas[1] = self.required_arenas[1]
                    .checked_add(1)
                    .ok_or("naval result plane count overflow")?;
                ensure(self.planes, self.required_arenas[1])?;
                let mut buffers = ship::HitBuffers {
                    air_hits: self.air,
                    naval_hits: self.hits,
                    lengths: [self.lengths[2], self.lengths[3]],
                    required: [self.required_arenas[2], self.required_arenas[3]],
                };
                let captured = plane::capture_details(memory, base, entry, &mut buffers);
                self.lengths[2..4].copy_from_slice(&buffers.lengths);
                self.required_arenas[2..4].copy_from_slice(&buffers.required);
                self.planes[self.lengths[1]] = captured?;
                self.lengths[1] += 1;
                s.planes[1] += 1;
                Ok(())
            })?;
            row.sides[side_index] = s;
        }
        self.rows[self.len] = row;
        self.len += 1;
        Ok(())
    }
}
fn ensure<T: Default + Clone>(rows: &mut Vec<T>, required: usize) -> Result<(), &'static str> {
    let mut capacity = rows.len();
    grow_capacity(&mut capacity, required);
    if rows.len() < capacity {
        resize_default(rows, capacity).map_err(|_| "collector allocation failed")?;
    }
    Ok(())
}
fn range<T>(items: &[T], span: [usize; 2]) -> &[T] {
    &items[span[0]..span[0] + span[1]]
}
