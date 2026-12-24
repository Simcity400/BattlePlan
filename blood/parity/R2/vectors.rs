#![allow(unused_imports, clippy::all)]
use replay_data::kit::{codec::*, rows::*, value::*};
use replay_data::{air::*, economy::*, events::*, events::event_feed_rows::*, intelligence::*, land::*, naval::*, politics::*, presentation::*, projects::*, wars::*, weather::*, world::*};
use std::{collections::BTreeMap, fmt::Write as _, fs, path::PathBuf, sync::Arc};

pub struct Random(u64);
impl Random {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }
    fn wide(&mut self) -> u64 {
        match self.next() % 8 {
            0 | 1 => 0,
            2 => u64::MAX - self.next() % 3,
            3 => self.next(),
            4 => self.next() % 4,
            _ => self.next() >> (self.next() % 64),
        }
    }
    fn one_in(&mut self, n: u64) -> bool { self.next() % n == 0 }
}

pub trait Rnd: Sized {
    fn rnd(r: &mut Random) -> Self;
    fn list(r: &mut Random) -> Vec<Self> { (0..if r.one_in(3) { 0 } else { r.next() % 4 }).map(|_| Self::rnd(r)).collect() }
}
macro_rules! whole { ($($t:ty),*) => { $(impl Rnd for $t { fn rnd(r: &mut Random) -> Self { r.wide() as $t } })* } }
whole!(u8, u16, u32, u64, i8, i16, i32);
impl Rnd for i64 { fn rnd(r: &mut Random) -> Self { let x = r.wide() as i64; if r.one_in(3) { x.wrapping_neg() } else { x } } }
impl Rnd for bool { fn rnd(r: &mut Random) -> Self { r.one_in(2) } }
impl Rnd for String { fn rnd(r: &mut Random) -> Self { ["", "plain", "Złoty é", "中"][(r.next() % 4) as usize].to_string() } }
impl<T: Rnd> Rnd for Option<T> { fn rnd(r: &mut Random) -> Self { if r.one_in(3) { None } else { Some(T::rnd(r)) } } }
impl<T: Rnd> Rnd for Vec<T> { fn rnd(r: &mut Random) -> Self { T::list(r) } }
impl<T: Rnd> Rnd for Arc<T> { fn rnd(r: &mut Random) -> Self { Arc::new(T::rnd(r)) } }
impl<T: Rnd> Rnd for Recorded<T> { fn rnd(r: &mut Random) -> Self { Recorded::Value(T::rnd(r)) } }
impl<T: Rnd, const N: usize> Rnd for [T; N] { fn rnd(r: &mut Random) -> Self { std::array::from_fn(|_| T::rnd(r)) } }

impl Rnd for Retired { fn rnd(_: &mut Random) -> Self { Retired } }
impl<T> Rnd for RetiredNested<T> { fn rnd(_: &mut Random) -> Self { Default::default() } }
impl<T> Rnd for RetiredKept<T> { fn rnd(_: &mut Random) -> Self { Default::default() } }
impl Rnd for game_values::fuel_demand::RequestedOperand { fn rnd(r: &mut Random) -> Self { Self { raw: Rnd::rnd(r), present: Rnd::rnd(r), effective: Rnd::rnd(r) } } }
impl<T: Rnd> Rnd for Witnessed<T> { fn rnd(r: &mut Random) -> Self { Self(Some(T::rnd(r))) } }
impl Rnd for EventFeedScript { fn rnd(r: &mut Random) -> Self { script(r, 8) } }
impl Rnd for EventFeedRoute { fn rnd(r: &mut Random) -> Self { loop { if let Ok(x) = Self::decode(&mut Decoder::new(&[(r.next() % 100) as u8])) { return x } } } }
impl Rnd for RetiredAccount { fn rnd(_: &mut Random) -> Self { Default::default() } }
macro_rules! retired { ($($t:ident),*) => { $(impl Rnd for $t { fn rnd(r: &mut Random) -> Self { $t(Rnd::rnd(r)) } })* } }
retired!(RetiredI64, RetiredI32, RetiredU8, RetiredBool, RetiredU32, RetiredU64, RetiredOptionalI64, RetiredU32List);
macro_rules! coded { ($($t:ident $n:ty),*) => { $(impl Rnd for $t { fn rnd(r: &mut Random) -> Self { loop { if let Ok(x) = $t::try_from((r.next() % 250) as $n) { return x } } } })* } }
coded!(GovernmentCause u8, PowerAction u8, PowerCause u16, PowerCurrency u8, PowerDailyCostKind u8, PowerObjectKind u8, PowerOperation u8, PowerOriginKind u8, PowerSite u16);
impl Rnd for PacketHour { fn rnd(_: &mut Random) -> Self { PacketHour::Host } }
impl Rnd for FuelAwardDayHour { fn rnd(r: &mut Random) -> Self { if r.one_in(2) { Self::Host } else { Self::Stamped(Rnd::rnd(r)) } } }
impl Rnd for FuelDemandHour { fn rnd(r: &mut Random) -> Self { if r.one_in(2) { Self::Host } else { Self::Stamped(Rnd::rnd(r)) } } }
impl Rnd for SpottingSample { fn rnd(_: &mut Random) -> Self { Self::Derived } }
impl Rnd for ManpowerReferences { fn rnd(r: &mut Random) -> Self { <Vec<u64>>::rnd(r).into() } }
impl Rnd for TemperatureWitness { fn rnd(r: &mut Random) -> Self { Self::new(Rnd::rnd(r)) } }
impl Rnd for SharedMarketPool { fn rnd(r: &mut Random) -> Self { MarketPool::rnd(r).into() } }
impl Rnd for SharedMarketPriceLevels { fn rnd(r: &mut Random) -> Self { <Vec<MarketPriceLevel>>::rnd(r).into() } }
impl Rnd for SharedMarketSubsidies { fn rnd(r: &mut Random) -> Self { <Vec<MarketSubsidy>>::rnd(r).into() } }
impl Rnd for SharedMarketVariables { fn rnd(r: &mut Random) -> Self { <Vec<MarketVariable>>::rnd(r).into() } }
impl Rnd for MapEventFaults { fn rnd(r: &mut Random) -> Self { Self::from_bits((r.next() % 256) as u16).unwrap() } }
impl Rnd for MapEventFamilyHealth {
    fn rnd(r: &mut Random) -> Self {
        loop {
            let faults = if r.one_in(2) { Default::default() } else { Rnd::rnd(r) };
            let x = Self { installed: Rnd::rnd(r), enabled: Rnd::rnd(r), complete: Rnd::rnd(r), faults, missed: Rnd::rnd(r) };
            if x.validate().is_ok() { return x }
        }
    }
}
impl Rnd for ReservedCountryIntelSample { fn rnd(r: &mut Random) -> Self { Self { sample_hour: Rnd::rnd(r), vector_count: r.wide() as u32 >> 1 } } }
impl Rnd for UnitCombatReference { fn rnd(r: &mut Random) -> Self { Self { combat: r.wide() | 1, kind: (r.next() % 3) as u8 } } }
impl Rnd for TemplateNameValue {
    fn rnd(r: &mut Random) -> Self {
        match r.next() % 3 { 0 => Self::SameAsDivisionTemplates, 1 => Self::Changed { literal: vec![], fallback_key: Some(Rnd::rnd(r)) }, _ => Self::Changed { literal: vec![7, 0xff], fallback_key: None } }
    }
}
impl Rnd for SparseBytes {
    fn rnd(r: &mut Random) -> Self {
        let (mut runs, mut end) = (vec![], 0u32);
        for i in 0..r.next() % 4 {
            let start = end + (r.next() % 200) as u32 + u32::from(i != 0);
            let bytes: Vec<u8> = (0..1 + r.next() % 5).map(|_| (r.next() as u8) | 1).collect();
            end = start + bytes.len() as u32;
            runs.push(ByteRun { start, bytes });
        }
        Self { len: end + (r.next() % 3) as u32, runs }
    }
}
impl Rnd for ProvinceWeatherModifiers {
    fn rnd(r: &mut Random) -> Self {
        let mut key = 0;
        Self { entries: (0..r.next() % 5).map(|_| { key += 1 + (r.next() % 90_000) as u32; ProvinceModifierEntry { key, value: Rnd::rnd(r) } }).collect() }
    }
}
impl Rnd for SubunitAdjusters { fn rnd(r: &mut Random) -> Self { Self { fixed: (0..5).map(|_| Rnd::rnd(r)).collect(), terrain: Rnd::rnd(r) } } }
impl Rnd for ModifierBreakdownNode {
    fn rnd(r: &mut Random) -> Self { Self { children: 0, value: Rnd::rnd(r), name: Rnd::rnd(r) } }
    fn list(r: &mut Random) -> Vec<Self> {
        let (mut nodes, mut pending) = (vec![], 1u32);
        while pending != 0 {
            let mut node = Self::rnd(r);
            node.children = if nodes.len() < 6 { (r.next() % 3) as u32 } else { 0 };
            pending = pending - 1 + node.children;
            nodes.push(node);
        }
        nodes
    }
}
impl Rnd for DivisionPanelSourceValue { fn rnd(r: &mut Random) -> Self { Self { key: Rnd::rnd(r), raw: Rnd::rnd(r) } } }
impl Rnd for DivisionPanelSourceNode {
    fn rnd(r: &mut Random) -> Self {
        let mut values: Vec<DivisionPanelSourceValue> = Rnd::rnd(r);
        values.sort_by_key(|x| x.key);
        values.dedup_by_key(|x| x.key);
        Self { children: Rnd::rnd(r), name: Rnd::rnd(r), values }
    }
}
impl Rnd for VariantDesignState {
    fn rnd(r: &mut Random) -> Self {
        let stat = |r: &mut Random| VariantStatEntry { index: (r.next() % 79) as u32, value: Rnd::rnd(r) };
        Self {
            parent: Rnd::rnd(r), max_version: Rnd::rnd(r), is_frame: Rnd::rnd(r), manpower: Rnd::rnd(r), auto_upgraded: Rnd::rnd(r), highlight: Rnd::rnd(r),
            can_upgrade_type: Rnd::rnd(r), can_upgrade_variant: Rnd::rnd(r), can_upgrade_modules: Rnd::rnd(r), role_icon_index: Rnd::rnd(r), division_names_group: Rnd::rnd(r),
            pending_parent_version: Rnd::rnd(r), module_priority_sum: Rnd::rnd(r), module_mission_exclusions: Rnd::rnd(r), terrain_attrition: Rnd::rnd(r), niches: Rnd::rnd(r),
            build_cost: Rnd::rnd(r), build_resources: Rnd::rnd(r), design_team: Rnd::rnd(r), design_team_serialized: false, design_team_traits: Rnd::rnd(r), design_team_bonus: Rnd::rnd(r),
            named_bonuses: Rnd::rnd(r), bonus_sources: (0..r.next() % 4).map(|_| r.wide() | 1).collect(), named_sources: (0..r.next() % 3).map(|_| r.wide() | 1).collect(),
            mission_stats: (0..r.next() % 3).map(|_| VariantMissionStats { mask: Rnd::rnd(r), stats: vec![stat(r), stat(r)] }).collect(),
            stat_cache: if r.one_in(3) {
                let n = 78 + (r.next() % 2) as usize;
                VariantStatsRow::cache_stats_for(n).map(|index| VariantStatEntry { index, value: Rnd::rnd(r) }).collect()
            } else { vec![] },
        }
    }
}
impl Rnd for EventFeedText { fn rnd(r: &mut Random) -> Self { Self::new(&<Vec<u8>>::rnd(r)).unwrap() } }
impl Rnd for EventFeedScope {
    fn rnd(r: &mut Random) -> Self {
        let id: Option<u32> = Rnd::rnd(r);
        Self {
            country: if id.is_some() { 1 + (r.next() % 300) as u32 } else { Rnd::rnd(r) }, random: Rnd::rnd(r), bindings: [0; 3], state: Rnd::rnd(r), references: Rnd::rnd(r),
            strategic_region: Rnd::rnd(r), combat_context_unrecorded: Rnd::rnd(r), target_storage_unrecorded: Rnd::rnd(r), tooltip_storage_unrecorded: Rnd::rnd(r),
            country_attempted: id.is_some() || r.one_in(2), country_names: if id.is_some() { Rnd::rnd(r) } else { None }, country_id: id,
        }
    }
}
impl Rnd for WindowVerdict { fn rnd(r: &mut Random) -> Self { loop { if let Some(x) = Self::from_code((r.next() % 10) as u32) { return x } } } }
impl Rnd for WindowKind { fn rnd(r: &mut Random) -> Self { [Self::Normal, Self::News, Self::Leader, Self::Operative][(r.next() % 4) as usize] } }
impl Rnd for OfferedOption { fn rnd(r: &mut Random) -> Self { Self { ordinal: Rnd::rnd(r), label: Rnd::rnd(r) } } }
impl Rnd for VerdictEntry { fn rnd(r: &mut Random) -> Self { Self { sequence: Rnd::rnd(r), verdict: Rnd::rnd(r) } } }
fn sometimes<T: Rnd>(r: &mut Random) -> Recorded<T> { if r.one_in(3) { Recorded::NotRecorded } else { Recorded::Value(Rnd::rnd(r)) } }
impl Rnd for EventPresentation {
    fn rnd(r: &mut Random) -> Self {
        Self {
            native_hour: Rnd::rnd(r), instance: Rnd::rnd(r), event_kind: Rnd::rnd(r), event_id: Rnd::rnd(r), actor: Rnd::rnd(r), rebuild: Rnd::rnd(r), kind: Rnd::rnd(r), shown: Rnd::rnd(r),
            option_count: Rnd::rnd(r), token: sometimes(r), title: sometimes(r), description: sometimes(r), picture: sometimes(r), options: sometimes(r),
        }
    }
}
impl Rnd for EventWindows {
    fn rnd(r: &mut Random) -> Self {
        Self { verdicts: if r.one_in(3) { Err(b"why".to_vec()) } else { Ok(Rnd::rnd(r)) }, presentations: Rnd::rnd(r), presentations_unrecorded: if r.one_in(3) { Some(b"why not".to_vec()) } else { None } }
    }
}

pub trait Fix { fn fix(&mut self, _r: &mut Random) {} }
fn small(r: &mut Random, n: u64) -> u8 { (r.next() % n) as u8 }
fn many<T: Rnd>(r: &mut Random, n: u64) -> Vec<T> { (0..n).map(|_| T::rnd(r)).collect() }
impl Fix for MapEventsRow {
    fn fix(&mut self, r: &mut Random) {
        self.from_hour = (r.wide() as i32) >> 2;
        self.to_hour = self.from_hour.saturating_add((r.next() % 30) as i32);
        self.first_sequence = r.next() % 1000;
        let mut at = r.next() % 3;
        for event in &mut self.events { at += 1 + r.next() % 5; event.sequence = at; }
        self.next_sequence = self.first_sequence.max(at + 1);
    }
}
impl Fix for NuclearStrikeRow {
    fn fix(&mut self, r: &mut Random) {
        for x in &mut self.refusals { x.count = x.count.max(1); }
        for x in &mut self.units { x.organisation_after = if x.organisation_before.is_none() { None } else { Some(Rnd::rnd(r)) } }
    }
}
impl Fix for VariantChangeRow {
    fn fix(&mut self, r: &mut Random) {
        let old = std::mem::take(self);
        self.sequence = r.next() >> 9 | 1;
        self.hour = old.hour;
        self.variant = r.wide() | 1;
        match r.next() % 7 {
            0 => self.scalar = Some(VariantScalarChange { obsolete: Some(1), ..Rnd::rnd(r) }),
            1 => { self.variant = 0; self.organisation = Some(VariantOrganisationChange { organisation: r.wide() | 1, live: Rnd::rnd(r) }) }
            2 | 3 => {
                let mut snapshot: VariantSnapshot = Rnd::rnd(r);
                snapshot.stats = many(r, 10);
                snapshot.definition.id = self.variant;
                for (i, x) in snapshot.modules.iter_mut().enumerate() { x.ordinal = i as u32 }
                for (i, x) in snapshot.upgrades.iter_mut().enumerate() { x.ordinal = i as u32 }
                self.removed = Rnd::rnd(r);
                self.snapshot = Some(snapshot)
            }
            4 => self.sources = Some(Rnd::rnd(r)),
            5 => self.flags = Some(Rnd::rnd(r)),
            _ => self.removed = true,
        }
    }
}
impl Fix for RocketProductionOutputRow {
    fn fix(&mut self, r: &mut Random) {
        self.variant |= 1;
        self.country = r.wide() as u32 | 1;
        self.ticks = 1 + self.ticks % 1000;
        self.deliveries = 1 + self.deliveries % 1000;
        self.unknown_design_ticks = 0;
        self.unknown_country_ticks = 0;
        self.inexact_ticks = if self.exact { 0 } else { self.ticks / 2 };
        self.inexact_deliveries = if self.units_exact { 0 } else { self.deliveries / 3 };
    }
}
impl Fix for CountryProductionModifiersRow {
    fn fix(&mut self, r: &mut Random) {
        self.trees = engine_reference_values::native_values::production_modifiers::KEYS.iter().map(|&key| {
            let failed = r.one_in(4);
            ProductionModifierTree { key, failure: if failed { b"no".to_vec() } else { vec![] }, nodes: if failed { vec![] } else { Rnd::rnd(r) } }
        }).collect();
    }
}
impl Fix for SubunitDesignRow {
    fn fix(&mut self, r: &mut Random) {
        let n = 78 + r.next() % 2;
        self.design.stats = many(r, n);
        for g in &mut self.design.battalion_mults { for s in &mut g.stats { s.selector %= 78 } }
    }
}
impl Fix for VariantBonusSnapshotRow { fn fix(&mut self, _: &mut Random) { self.id |= 1; self.source.trait_name = None; for s in &mut self.source.stats { s.index %= 79 } } }
impl Fix for FrontRow {
    fn fix(&mut self, r: &mut Random) {
        self.section_ids.sort();
        self.section_ids.dedup();
        let mut end = 0;
        self.section_ends = self.section_ids.iter().map(|_| { end += 2 * (r.next() % 3) as u32; end }).collect();
        self.province_pairs = many(r, end.into());
    }
}
impl Fix for ArmyOrderPlanRow {
    fn fix(&mut self, r: &mut Random) {
        if let Recorded::Value(Some(x)) = &mut self.child_fronts {
            x.area_province_count = 3 + x.area_province_count % 50;
            let n = r.next() % 4;
            x.count = Some(n as u32);
            x.group_child_count = (n != 0).then_some(9);
            let mut sections: Vec<OrderChildFront> = many(r, n);
            for s in &mut sections { s.group = (7 << 32) | 53 }
            x.sections = Some(sections);
        }
    }
}
impl Fix for DivisionEtaInputsRow {
    fn fix(&mut self, r: &mut Random) {
        let n = r.next() % 4;
        self.leg_river_combined = many(r, n);
        self.leg_transport_speed = if r.one_in(3) { vec![] } else { many(r, n) };
        self.leg_rail_speed = many(r, n);
        for (i, x) in self.terrain_speed.iter_mut().enumerate() { x.terrain = i as i32 * 3 + 1 }
    }
}
impl Fix for CountryStabilityInputRow {
    fn fix(&mut self, r: &mut Random) {
        self.keys = self.totals().iter().map(|t| if t.is_some() { 7 } else { u32::MAX }).chain([3, 4]).collect();
        self.at_war = small(r, 2);
        self.offensive_war = small(r, 2);
        self.defensive_war = small(r, 2);
    }
}
fn why(known: bool) -> Vec<u8> { if known { vec![] } else { b"unread".to_vec() } }
impl Fix for CountryGameScoreInputRow {
    fn fix(&mut self, r: &mut Random) {
        self.army_error = why(self.army_count.is_some());
        self.land_error = why(self.land_count.is_some());
        self.air_state = small(r, 3);
        self.air_error = why(self.air_state != 0);
        if self.air_state != 2 { self.first_sites.clear() }
        for s in &mut self.first_sites { s.access = small(r, 3); s.error = why(s.access != 0) }
        let mut sum = Some(0i32);
        for f in &mut self.fleets { f.error = why(f.task_forces.is_some()); sum = sum.zip(f.task_forces).map(|(a, b)| a.wrapping_add(b)) }
        self.navy_count = if r.one_in(4) { None } else { sum };
        self.navy_error = why(self.navy_count.is_some());
    }
}
impl Fix for AirWingGameScoreStatsRow {
    fn fix(&mut self, _: &mut Random) {
        self.mission_index = self.mission_index.map(|x| (x as i8).into());
        self.planes_error = why(self.planes.is_some());
        self.stat_error = why(self.stat_raw.is_some());
        self.mission_error = why(self.mission_index.is_some());
    }
}
impl Fix for GameScoreMultiplierRow {
    fn fix(&mut self, _: &mut Random) {
        self.id = 0;
        self.total_error = why(self.total_raw.is_some());
        self.army_error = why(self.army_raw.is_some());
        self.navy_error = why(self.navy_raw.is_some());
        self.air_error = why(self.air_raw.is_some());
        self.industry_error = why(self.industry_raw.is_some());
        self.land_error = why(self.land_raw.is_some());
    }
}
impl Fix for CountryPowerDailyRow {
    fn fix(&mut self, r: &mut Random) {
        self.day_hour = (r.next() % 100_000) as i32 * 24 - 24_000;
        let (a, b): (i64, i64) = (Rnd::rnd(r), Rnd::rnd(r));
        let pp = !r.one_in(3);
        self.pp_gross_gain_raw = pp.then_some(a);
        self.pp_cost_raw = pp.then_some(b);
        self.pp_net_gain_raw = pp.then_some(a.wrapping_sub(b));
        self.pp_realized_delta_raw = pp.then(|| Rnd::rnd(r));
        self.pp_sequence = pp.then(|| Rnd::rnd(r));
        let cp = self.cp_gain_raw.is_some();
        self.cp_realized_delta_raw = cp.then(|| Rnd::rnd(r));
        self.cp_sequence = cp.then(|| Rnd::rnd(r));
    }
}
impl Fix for CountryPowerDailyCostRow { fn fix(&mut self, r: &mut Random) { self.day_hour = (r.next() % 100_000) as i32 * 24 - 24_000 } }
impl Fix for WeatherProvinceRow {
    fn fix(&mut self, r: &mut Random) { self.clock.source = Recorded::Value(1); if r.one_in(3) { self.clock = DayNightClock::UPDATED } }
}
impl Fix for NavalProvinceCombatRow { fn fix(&mut self, r: &mut Random) { self.kinds = self.combats.iter().map(|_| small(r, 3)).collect() } }
impl Fix for FuelDemandPartRow { fn fix(&mut self, _: &mut Random) { self.kind = self.part.kind(); self.ident = self.part.ident() } }
impl Fix for FuelAwardRecipientRow {
    fn fix(&mut self, r: &mut Random) {
        self.kind = small(r, 3);
        self.first_offset = small(r, 24);
        self.last_offset = small(r, u64::from(self.first_offset) + 1);
        if !self.name_present { self.name.clear() }
    }
}
impl Fix for EquipmentDestructionRow {
    fn fix(&mut self, _: &mut Random) {
        if self.amount_raw == 0 { self.amount_raw = 5 }
        self.coverage = Recorded::Value(EquipmentDestructionCoverage::Complete);
        self.unavailable_reason = Recorded::Value(Default::default());
    }
}
const FATES: [DivisionDeletionDisposition; 6] = {
    use DivisionDeletionDisposition::*;
    [Loss, Returned, Merged, HqTransferred, VolunteerTransferred, ExileTransferred]
};
impl Fix for DivisionEquipmentDeletionRow {
    fn fix(&mut self, r: &mut Random) {
        self.division_handle |= 1 << 32;
        let lost = r.one_in(2);
        self.disposition = if lost { DivisionDeletionDisposition::Loss } else { FATES[1 + r.next() as usize % 5] };
        self.cause = lost.then(|| loop { let cause = EquipmentDestructionCause::try_from(small(r, 27)).unwrap(); if cause.is_division_deletion() { return cause } });
    }
}
impl Fix for CharacterRoleTraitRow {
    fn fix(&mut self, r: &mut Random) {
        self.kind = small(r, 3);
        if self.tokens.is_empty() { self.tokens = many(r, 1) }
        let n = self.tokens.len() as u64;
        self.definitions = if self.kind == 2 { self.role = 0; vec![] } else { many(r, n) }
    }
}
impl Fix for OperationCompletionRow {
    fn fix(&mut self, r: &mut Random) {
        self.description_error = small(r, 3);
        if self.description_error == 0 { self.description_required = self.effect_description.len() as u64 } else { self.effect_description.clear() }
    }
}
impl Fix for AirLossEventRow {
    fn fix(&mut self, r: &mut Random) {
        self.family_base = [0, 3, 10, 17, 24, 30, 40, 44, 51, 58, 65, 71, 81][(r.next() % 13) as usize];
        self.native_cause = (r.next() % 8) as u32;
        self.daily_slot = (r.next() % 30) as u32;
        self.amount_raw |= 1
    }
}
impl Fix for DivisionMovementRow {
    fn fix(&mut self, _: &mut Random) { if let Recorded::Value(Some(x)) = &self.combat_references { self.combat_count = x.entries.len() as u32 } }
}
impl Fix for RailwayGunCounterInputRow {
    fn fix(&mut self, _: &mut Random) { if let Recorded::Value(Some(x)) = &self.combat_references { self.combat_count = x.entries.len() as u32 } }
}
impl Fix for PropagandaEffortRow {
    fn fix(&mut self, r: &mut Random) {
        self.derived_drift = 0;
        if r.one_in(3) { self.sequence = u64::MAX; self.derived_drift = small(r, 2); if self.derived_drift == 1 { self.stability = 0; self.war_support = 0 } }
    }
}
impl Fix for EventFeedHistoryRow {
    fn fix(&mut self, r: &mut Random) {
        self.script_refusals = small(r, 32);
        self.script_tokens = (0..40).map(|_| r.next() as u8).collect();
        self.script_scopes = many(r, 5);
        let mut sequence = r.wide() >> 1;
        for event in &mut self.events {
            sequence += 1 + r.next() % 3 * (r.next() % 900);
            event.sequence = sequence;
            event.generation = self.generation;
            event.hour = self.read_hour.saturating_sub((r.wide() as i32 & i32::MAX) >> (r.next() % 31));
            let source = r.next() % 24;
            event.source = EventFeedSource::decode(&mut Decoder::new(&[source as u8])).unwrap();
            if r.one_in(4) { event.cause = Recorded::NotRecorded }
            event.script = (source >= 8).then(|| script(r, source));
        }
        let (all, annexed) = (self.events.len() as u64, self.events.iter().filter(|e| e.source == EventFeedSource::Annex).count() as u64);
        self.failure = None;
        self.outstanding = annexed;
        self.counts = Some(EventFeedCounts { acquired: all + 2, settled: all - annexed + 2, failed: 1, rejected: Rnd::rnd(r) });
        self.coverage = if annexed == 0 { EventFeedCoverage::Complete } else { EventFeedCoverage::Partial };
        if r.one_in(3) {
            self.counts = None;
            self.outstanding = Rnd::rnd(r);
            self.failure = Some(b"why".to_vec());
            self.coverage = if r.one_in(2) { EventFeedCoverage::Unavailable } else { EventFeedCoverage::Partial }
        }
    }
}
fn script(r: &mut Random, source: u64) -> EventFeedScript {
    use EventFeedScriptChange::*;
    use decisions::{DecisionChange, Operation};
    let mut s = EventFeedScript {
        token_start: 3, token_len: (r.next() % 9) as u32, scope_start: 1, scope_len: 0, native_event: Rnd::rnd(r), instance: Rnd::rnd(r), option: (source == 10).then(|| Rnd::rnd(r)), country_target: Rnd::rnd(r),
        numeric_target: Rnd::rnd(r), lifecycle: Rnd::rnd(r), days: Rnd::rnd(r), scope_unrecorded: r.one_in(5), token_unrecorded: false, change: None,
    };
    if source == 17 {
        s.scope_unrecorded = false;
        let decision = |r: &mut Random, operation, container| DecisionChange { ordinal: Rnd::rnd(r), flags: Rnd::rnd(r), ..DecisionChange::new(operation, container) };
        let change = match r.next() % 19 {
            0 => PendingBaseline, 1 => PendingStored { due_hour: Rnd::rnd(r) }, 2 => PendingReady, 3 => PendingRemoved, 4 => FiredBaseline, 5 => FiredMember, 6 => FiredRemoved, 7 => FiredReady, 8 => DelayedBaseline,
            9 => DelayedStored { remaining: Rnd::rnd(r) }, 10 => DelayedReady, 11 => DelayedEmpty, 12 => DelayedAdvance { count: Rnd::rnd(r), finished: Rnd::rnd(r) }, 13 => DelayedRemoved { iteration: true, visited: Rnd::rnd(r) },
            14 => DelayedRemoved { iteration: false, visited: false }, 15 => DelayedRefused, 16 => Decision(DecisionChange { political_power: Some(Rnd::rnd(r)), ..decision(r, Operation::Rebuild, 3) }),
            17 => { let c = small(r, 6); Decision(decision(r, Operation::PassBegin, c)) }
            _ => { let c = small(r, 6); Decision(decision(r, Operation::Store, c)) }
        };
        let stored = matches!(change, PendingStored { .. } | DelayedStored { .. });
        let identity = stored || matches!(change, FiredMember | FiredRemoved);
        let kept = stored || matches!(change, PendingRemoved | DelayedRemoved { .. }) || matches!(change, Decision(d) if d.operation == Operation::Store);
        s.native_event = identity.then(|| Rnd::rnd(r));
        s.instance = kept.then(|| 1 + r.wide() as u32 / 2);
        s.scope_len = if stored { 1 + (r.next() % 4) as u32 } else { 0 };
        if !matches!(change, Decision(_)) {
            s.country_target = None;
            s.numeric_target = None;
            if !identity { s.token_len = 0 }
            if change == DelayedRefused { s.token_len = 4 }
        }
        s.change = Some(change);
    } else if matches!(source, 12..=16 | 18 | 23) && r.one_in(2) {
        s.native_event = None;
        s.scope_unrecorded = false;
        s.instance = Some(3);
        s.change = Some(Decision(DecisionChange { ordinal: Rnd::rnd(r), ..DecisionChange::new(Operation::Erase, small(r, 6)) }))
    }
    s
}

struct Out { folder: PathBuf, all: Vec<u8>, rows: u64, tables: u64, few: usize, r: Random }
const TOGETHER: [&[&str]; 5] = [
    &["temperature.drift", "temperature.staged", "temperature.working"], &["temperature.temperature", "temperature.drift", "temperature.staged", "temperature.working"],
    &["clock.source"], &["clock.local_hour", "clock.night_factor", "clock.source"], &["coverage", "unavailable_reason"],
];
fn without<R: RowCodec + Fields>(row: &R, lacking: u64) -> Result<R, String> {
    let mut cells: Vec<Vec<u8>> = vec![];
    row.visit_wire(&mut |_, field| { let mut bytes = Vec::new(); field.encode(&mut bytes)?; cells.push(bytes); Ok(()) }).unwrap();
    R::from_wire(row.key(), &mut |at| if lacking >> at & 1 == 1 { Ok(Field::NotRecorded) } else { R::SCHEMA[at].decode(&mut Decoder::new(&cells[at])) }).map_err(|why| {
        let why = why.to_string();
        if why.contains("absent row field") || why.contains("not recorded row field") { "absent".to_string() } else { why }
    })
}
fn missing<R: RowCodec + Fields>(row: &R, r: &mut Random, any: bool) -> u64 {
    let places: Vec<usize> = (0..R::SCHEMA.len()).filter(|&at| !matches!(without(row, 1 << at), Err(why) if why == "absent")).collect();
    if places.is_empty() { return 0 }
    let sets: Vec<u64> = TOGETHER.iter().filter(|set| set.iter().all(|name| R::NAMES.contains(name))).map(|set| set.iter().map(|name| 1 << R::NAMES.iter().position(|x| x == name).unwrap()).sum()).collect();
    for _ in 0..30 {
        let one = places[r.next() as usize % places.len()];
        let mask: u64 = match r.next() % 4 {
            _ if !sets.is_empty() && r.one_in(2) => sets.iter().filter(|_| r.one_in(2)).fold(0, |a, b| a | b),
            0 | 1 => 1 << one,
            2 => places.iter().filter(|_| r.one_in(2)).map(|at| 1 << at).sum(),
            _ => places.iter().filter(|&&at| at >= one).map(|at| 1 << at).sum(),
        };
        if mask != 0 && (any || without(row, mask).is_ok()) { return mask }
    }
    0
}
fn block(file: &mut Vec<u8>, bytes: &[u8]) { file.extend_from_slice(&(bytes.len() as u32).to_le_bytes()); file.extend_from_slice(bytes); }
impl Out {
    fn old<R: RowCodec + Fields + Show>(&mut self, name: &str, rows: &[R]) {
        let rows = &rows[..rows.len().min(if self.few < 100 { 0 } else { 20 })];
        let (mut bytes, mut file, mut told) = (Vec::new(), Vec::new(), String::new());
        encode_typed(rows, &mut bytes).unwrap();
        file.extend_from_slice(&(rows.len() as u32).to_le_bytes());
        block(&mut file, &bytes);
        for (at, row) in rows.iter().enumerate() {
            let alone = if at == 0 { R::SCHEMA.len() } else { 0 };
            for i in 0..alone + 3 {
                let lacking = if i < alone { 1 << i } else { missing(row, &mut self.r, i == alone) };
                if lacking == 0 { continue }
                file.extend_from_slice(&(at as u32).to_le_bytes());
                file.extend_from_slice(&lacking.to_le_bytes());
                match without(row, lacking) { Ok(row) => { told.push_str("read "); row.show(&mut told) } Err(why) => { told.push_str("refused "); told.push_str(&why) } }
                told.push('\n');
            }
        }
        fs::write(self.folder.join(format!("{name}.old")), file).unwrap();
        fs::write(self.folder.join(format!("{name}.aged")), told).unwrap();
    }
    fn hurt<R: RowCodec + Fields + Show>(&mut self, name: &str, rows: &[R]) {
        if self.few < 100 { return }
        let rows = &rows[..rows.len().min(8)];
        let (mut bytes, mut file, mut told) = (Vec::new(), Vec::new(), String::new());
        encode_typed(rows, &mut bytes).unwrap();
        file.extend_from_slice(&(rows.len() as u32).to_le_bytes());
        block(&mut file, &bytes);
        for _ in 0..if bytes.is_empty() { 0 } else if name == "EventFeedHistory" { 6000 } else { 150 } {
            let (place, mask) = (self.r.next() as usize % bytes.len(), 1 + (self.r.next() % 255) as u8);
            file.extend_from_slice(&(place as u32).to_le_bytes());
            file.push(mask);
            let mut bad = bytes.clone();
            bad[place] ^= mask;
            let mut input = Decoder::new(&bad);
            match decode_typed::<R>(rows.len(), &mut input).and_then(|read| validate_typed(&read).map(|_| read)) {
                Err(why) => writeln!(told, "refused: {why}").unwrap(),
                Ok(read) => {
                    let mut text = String::new();
                    for row in &read { row.show(&mut text) }
                    let sum = text.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |sum, byte| (sum ^ u64::from(byte)).wrapping_mul(0x100_0000_01b3));
                    writeln!(told, "{} left, {sum}", input.remaining()).unwrap();
                }
            }
        }
        fs::write(self.folder.join(format!("{name}.hurt")), file).unwrap();
        fs::write(self.folder.join(format!("{name}.read")), told).unwrap();
    }
    fn odd<R: RowCodec + Fields + Rnd + Fix + Show>(&mut self, name: &str) {
        let (mut file, mut text) = (Vec::new(), String::new());
        for i in 0..if self.few < 100 { 0 } else { 240 } {
            let mut row = [R::rnd(&mut self.r)];
            round_rows_to_display(&mut row);
            let [mut row] = row;
            if i % 3 != 0 {
                let good: R = self.row(name);
                let (mut mine, mut theirs, mut mixed) = (Vec::new(), Vec::new(), Vec::new());
                good.encode_fields(&mut mine).unwrap();
                if row.encode_fields(&mut theirs).is_err() { continue }
                let (mut a, mut b) = (Decoder::new(&mine), Decoder::new(&theirs));
                let chosen = self.r.next() as usize % R::SCHEMA.len();
                for (at, kind) in R::SCHEMA.iter().enumerate() {
                    let (x, y) = (a.rest(), b.rest());
                    kind.decode(&mut a).unwrap();
                    kind.decode(&mut b).unwrap();
                    if at == chosen { mixed.extend_from_slice(&y[..y.len() - b.remaining()]) } else { mixed.extend_from_slice(&x[..x.len() - a.remaining()]) }
                }
                let Ok(mix) = R::decode_fields(good.key(), &mut Decoder::new(&mixed)) else { continue };
                row = mix;
            }
            let mut fields = Vec::new();
            if row.encode_fields(&mut fields).is_err() || check_native_key(row.key(), R::KEY_BITS).is_err() { continue }
            let Ok(row) = R::decode_fields(row.key(), &mut Decoder::new(&fields)) else { continue };
            let mut bytes = Vec::new();
            put_varint(&mut bytes, row.key());
            bytes.extend_from_slice(&fields);
            block(&mut file, &bytes);
            text.push_str(&row.check_key_fields().map_or_else(|e| e.to_string(), |_| "ok".to_string()));
            text.push('\n');
        }
        fs::write(self.folder.join(format!("{name}.odd")), file).unwrap();
        fs::write(self.folder.join(format!("{name}.said")), text).unwrap();
    }
    fn row<R: RowCodec + Fields + Rnd + Fix + Show>(&mut self, name: &str) -> R {
        let mut last = String::new();
        for _ in 0..20_000 {
            let mut row = R::rnd(&mut self.r);
            row.fix(&mut self.r);
            let mut rows = [row];
            round_rows_to_display(&mut rows);
            match rows[0].check_key_fields().and_then(|_| check_native_key(rows[0].key(), R::KEY_BITS)).and_then(|_| encode_typed(&rows, &mut Vec::new())) {
                Ok(()) => {
                    let [row] = rows;
                    let mut fields = Vec::new();
                    row.encode_fields(&mut fields).unwrap();
                    let told = |row: &R| { let mut text = String::new(); row.show(&mut text); text };
                    if R::decode_fields(row.key(), &mut Decoder::new(&fields)).is_ok_and(|again| told(&again) == told(&row)) { return row }
                    last = "the key has no room for its fields".to_string();
                }
                Err(e) => last = e.to_string(),
            }
        }
        panic!("{name}: no valid row by chance: {last}");
    }
    fn changed<R: RowCodec + Fields + Rnd + Fix + Show>(&mut self, name: &str, row: &R) -> R {
        for _ in 0..100 {
            let other: R = self.row(name);
            let (mut mine, mut theirs, mut mixed) = (Vec::new(), Vec::new(), Vec::new());
            row.encode_fields(&mut mine).unwrap();
            other.encode_fields(&mut theirs).unwrap();
            let (mut a, mut b) = (Decoder::new(&mine), Decoder::new(&theirs));
            let all = self.r.one_in(8);
            for kind in R::SCHEMA {
                let (x, y) = (a.rest(), b.rest());
                kind.decode(&mut a).unwrap();
                kind.decode(&mut b).unwrap();
                if all || self.r.one_in(4) { mixed.extend_from_slice(&y[..y.len() - b.remaining()]) } else { mixed.extend_from_slice(&x[..x.len() - a.remaining()]) }
            }
            if let Ok(x) = R::decode_fields(row.key(), &mut Decoder::new(&mixed)) && x.check_key_fields().is_ok() { return x }
        }
        row.clone()
    }
    fn table<R: RowCodec + Fields + Rnd + Fix + Show>(&mut self, name: &str, _number: u16) {
        let mut columns = String::new();
        for (at, column) in R::NAMES.iter().enumerate() {
            let step = R::STEPS[at].map_or("-".to_string(), |step| format!("{} {:?}", step.raw(), step.rounding()));
            writeln!(columns, "{column}\t{:?}\t{step}", R::SCHEMA[at]).unwrap();
        }
        let single = R::KEY_BITS == 0;
        let count = if single { 1 } else { self.few };
        let (mut old, mut new): (BTreeMap<u128, R>, BTreeMap<u128, R>) = Default::default();
        for _ in 0..3 * count {
            if old.len() >= count { break }
            let row: R = self.row(name);
            let key = row.key();
            if old.contains_key(&key) || new.contains_key(&key) { continue }
            let after = self.changed(name, &row);
            match self.r.next() % 6 {
                0 if !single => { new.insert(key, after); }
                1 if !single => { old.insert(key, row); }
                2 if !single => { new.insert(key, row.clone()); old.insert(key, row); }
                _ => { new.insert(key, after); old.insert(key, row); }
            }
        }
        let (old, new): (Vec<R>, Vec<R>) = (old.into_values().collect(), new.into_values().collect());
        let mut file = Vec::new();
        for rows in [&old, &new] {
            let mut bytes = Vec::new();
            encode_typed(rows, &mut bytes).unwrap();
            file.extend_from_slice(&(rows.len() as u32).to_le_bytes());
            block(&mut file, &bytes);
        }
        let (mut changes, mut deleted) = (Vec::new(), Vec::new());
        encode_changes_typed(&new, &old, &mut changes, &mut deleted, None).unwrap();
        block(&mut file, &changes);
        let mut text = String::new();
        for row in new.iter().take(40) { row.show(&mut text); text.push('\n') }
        block(&mut self.all, name.as_bytes());
        block(&mut self.all, columns.as_bytes());
        self.all.extend_from_slice(&file);
        fs::write(self.folder.join(format!("{name}.columns")), columns).unwrap();
        fs::write(self.folder.join(format!("{name}.rows")), file).unwrap();
        fs::write(self.folder.join(format!("{name}.text")), text).unwrap();
        self.odd::<R>(name);
        self.hurt::<R>(name, &new);
        self.old::<R>(name, &new);
        self.rows += (old.len() + new.len()) as u64;
        self.tables += 1;
    }
}

fn main() {
    let mut args = std::env::args().skip(1);
    let folder = PathBuf::from(args.next().expect("the folder to write into"));
    let few = args.next().map_or(300, |n| n.parse().expect("how many rows a table"));
    fs::create_dir_all(&folder).unwrap();
    let mut out = Out { folder, all: vec![], rows: 0, tables: 0, few, r: Random(0x9e37_79b9_7f4a_7c15) };
    tables(&mut out);
    facts(&mut out);
    traces(&mut out);
    fs::write(out.folder.join("every-table.rows"), &out.all).unwrap();
    println!("{} tables, {} rows", out.tables, out.rows);
}

impl Rnd for EventFeedHistoryRow { fn rnd(r: &mut Random) -> Self { Self { generation: Rnd::rnd(r), read_hour: Rnd::rnd(r), coverage: Rnd::rnd(r), counts: Rnd::rnd(r), outstanding: Rnd::rnd(r), failure: Rnd::rnd(r), script_refusals: Rnd::rnd(r), events: Rnd::rnd(r), script_tokens: Rnd::rnd(r), script_scopes: Rnd::rnd(r), windows: Rnd::rnd(r) } } }
impl Rnd for EventFeedEvent { fn rnd(r: &mut Random) -> Self { Self { sequence: Rnd::rnd(r), generation: Rnd::rnd(r), hour: Rnd::rnd(r), source: Rnd::rnd(r), actor: Rnd::rnd(r), target: Rnd::rnd(r), cause: Rnd::rnd(r), script: Rnd::rnd(r) } } }
impl Rnd for EventFeedEventIdentity { fn rnd(r: &mut Random) -> Self { Self { kind: Rnd::rnd(r), id: Rnd::rnd(r) } } }
impl Rnd for EventFeedCause { fn rnd(r: &mut Random) -> Self { Self { route: Rnd::rnd(r), within: Rnd::rnd(r), conference: Rnd::rnd(r), state: Rnd::rnd(r), ally: Rnd::rnd(r), reason: Rnd::rnd(r), flags: Rnd::rnd(r) } } }
impl Rnd for EventFeedCountry { fn rnd(r: &mut Random) -> Self { Self { reference: Rnd::rnd(r), id: Rnd::rnd(r), instance: Rnd::rnd(r) } } }
impl Rnd for EventFeedSource { fn rnd(r: &mut Random) -> Self { match r.next() % 24 { 0 => Self::Declaration, 1 => Self::Join, 2 => Self::CivilWarWarTransfer, 3 => Self::Annex, 4 => Self::WarEnded, 5 => Self::Release, 6 => Self::StateTransfer, 7 => Self::PeaceConference, 8 => Self::ScriptEvent, 9 => Self::NewsEvent, 10 => Self::EventOption, 11 => Self::DecisionSelected, 12 => Self::DecisionRemoved, 13 => Self::DecisionCancelled, 14 => Self::DecisionTimedOut, 15 => Self::DecisionActivated, 16 => Self::DecisionCompleted, 17 => Self::ScriptState, 18 => Self::DecisionReenabled, 19 => Self::DecisionRemovalEffect, 20 => Self::DecisionCancellationEffect, 21 => Self::DecisionCompletionEffect, 22 => Self::DecisionTimeoutEffect, _ => Self::DecisionDurationChanged } } }
impl Rnd for EventFeedCounts { fn rnd(r: &mut Random) -> Self { Self { acquired: Rnd::rnd(r), settled: Rnd::rnd(r), failed: Rnd::rnd(r), rejected: Rnd::rnd(r) } } }
impl Rnd for EventFeedCoverage { fn rnd(r: &mut Random) -> Self { match r.next() % 3 { 0 => Self::Unavailable, 1 => Self::Partial, _ => Self::Complete } } }
impl Rnd for AttritionModifierBreakdownRow { fn rnd(r: &mut Random) -> Self { Self { accumulator: Rnd::rnd(r), key: Rnd::rnd(r), nodes: Rnd::rnd(r) } } }
impl Rnd for NavalModifierBreakdownRow { fn rnd(r: &mut Random) -> Self { Self { accumulator: Rnd::rnd(r), key: Rnd::rnd(r), uses: Rnd::rnd(r), nodes: Rnd::rnd(r) } } }
impl Rnd for NavalModifierUse { fn rnd(r: &mut Random) -> Self { Self { combat: Rnd::rnd(r), side: Rnd::rnd(r), battle_slot: Rnd::rnd(r), source_scope: Rnd::rnd(r), source_index: Rnd::rnd(r), order: Rnd::rnd(r) } } }
impl Rnd for PowerBalanceModifierBreakdownRow { fn rnd(r: &mut Random) -> Self { Self { record: Rnd::rnd(r), sources: Rnd::rnd(r), daily: Rnd::rnd(r), weekly: Rnd::rnd(r) } } }
impl Rnd for ReserveModifierTreeRow { fn rnd(r: &mut Random) -> Self { Self { kind: Rnd::rnd(r), owner: Rnd::rnd(r), name: Rnd::rnd(r), nodes: Rnd::rnd(r) } } }
impl Rnd for ReserveModifierBreakdownRow { fn rnd(r: &mut Random) -> Self { Self { kind: Rnd::rnd(r), owner: Rnd::rnd(r), nodes: Rnd::rnd(r) } } }
impl Rnd for RiverRelationRow { fn rnd(r: &mut Random) -> Self { Self { owner: Rnd::rnd(r), controller: Rnd::rnd(r), entry: Rnd::rnd(r) } } }
impl Rnd for CountryUnitSpeedEntryRow { fn rnd(r: &mut Random) -> Self { Self { country: Rnd::rnd(r), key: Rnd::rnd(r), entry: Rnd::rnd(r) } } }
impl Rnd for CoreSupplyAccessRow { fn rnd(r: &mut Random) -> Self { Self { owner: Rnd::rnd(r), province: Rnd::rnd(r), access: Rnd::rnd(r) } } }
impl Rnd for MovementStateTermRow { fn rnd(r: &mut Random) -> Self { Self { state: Rnd::rnd(r), roster: Rnd::rnd(r), owner: Rnd::rnd(r), terms: Rnd::rnd(r) } } }
impl Rnd for StateMovementTerms { fn rnd(r: &mut Random) -> Self { Self { army_speed: Rnd::rnd(r), attack_speed: Rnd::rnd(r), relation_speed: Rnd::rnd(r), branch: Rnd::rnd(r) } } }
impl Rnd for OwnerTransportSpeedRow { fn rnd(r: &mut Random) -> Self { Self { owner: Rnd::rnd(r), region: Rnd::rnd(r), speed: Rnd::rnd(r) } } }
impl Rnd for HumanControllerRow { fn rnd(r: &mut Random) -> Self { Self { country: Rnd::rnd(r), count: Rnd::rnd(r) } } }
impl Rnd for PlayerRow { fn rnd(r: &mut Random) -> Self { Self { ordinal: Rnd::rnd(r), id: Rnd::rnd(r), country: Rnd::rnd(r), flags: Rnd::rnd(r), user: Rnd::rnd(r), name: Rnd::rnd(r) } } }
impl Rnd for FactionMemberRow { fn rnd(r: &mut Random) -> Self { Self { country: Rnd::rnd(r), faction: Rnd::rnd(r), ordinal: Rnd::rnd(r) } } }
impl Rnd for FactionRow { fn rnd(r: &mut Random) -> Self { Self { id: Rnd::rnd(r), name: Rnd::rnd(r), template_token: Rnd::rnd(r), color_red: Rnd::rnd(r), color_green: Rnd::rnd(r), color_blue: Rnd::rnd(r), color_alpha: Rnd::rnd(r), color_overridden: Rnd::rnd(r) } } }
impl Rnd for WarRelationRow { fn rnd(r: &mut Random) -> Self { Self { first_country: Rnd::rnd(r), second_country: Rnd::rnd(r), start_hour: Rnd::rnd(r), end_hour: Rnd::rnd(r), cancel: Rnd::rnd(r), first_casualties: Rnd::rnd(r), second_casualties: Rnd::rnd(r), first_unknown_casualties: Rnd::rnd(r), second_unknown_casualties: Rnd::rnd(r), first_was_instigator: Rnd::rnd(r) } } }
impl Rnd for StateRow { fn rnd(r: &mut Random) -> Self { Self { infrastructure: Rnd::rnd(r), id: Rnd::rnd(r), owner: Rnd::rnd(r), controller: Rnd::rnd(r), movement_infrastructure: Rnd::rnd(r), manpower_available: Rnd::rnd(r), manpower_locked: Rnd::rnd(r), custom_name: Rnd::rnd(r), owner_name: Rnd::rnd(r), continent: Rnd::rnd(r), railway_infrastructure: Rnd::rnd(r), population: Rnd::rnd(r), best_vp_index: Rnd::rnd(r), single_controller: Rnd::rnd(r), category: Rnd::rnd(r), marked_owners: Rnd::rnd(r) } } }
impl Rnd for StateInfrastructure { fn rnd(r: &mut Random) -> Self { Self { building_type: Rnd::rnd(r), level: Rnd::rnd(r), maximum: Rnd::rnd(r) } } }
impl Rnd for ProvinceRow { fn rnd(r: &mut Random) -> Self { Self { id: Rnd::rnd(r), state: Rnd::rnd(r), owner: Rnd::rnd(r), controller: Rnd::rnd(r), victory_points: Rnd::rnd(r), fort_positive: Rnd::rnd(r), move_gate: Rnd::rnd(r), port_sea: Rnd::rnd(r), attack: Rnd::rnd(r), selected_areas: Rnd::rnd(r), fort_bunker: Rnd::rnd(r), controller_area: Rnd::rnd(r), owner_area: Rnd::rnd(r), area_node: Rnd::rnd(r) } } }
impl Rnd for ControllerAreaNode { fn rnd(r: &mut Random) -> Self { Self { first_land: Rnd::rnd(r), neighbours: Rnd::rnd(r) } } }
impl Rnd for ProvinceAttackInputs { fn rnd(r: &mut Random) -> Self { Self { sample_hour: Rnd::rnd(r), fort_sum: Rnd::rnd(r), land_bunker_effectiveness_factor: Rnd::rnd(r) } } }
impl Rnd for CountryLinkRow { fn rnd(r: &mut Random) -> Self { Self { id: Rnd::rnd(r), canonical_slot: Rnd::rnd(r) } } }
impl Rnd for CountryRow { fn rnd(r: &mut Random) -> Self { Self { id: Rnd::rnd(r), canonical_slot: Rnd::rnd(r), tag: Rnd::rnd(r), political_power_raw: Rnd::rnd(r), command_power_raw: Rnd::rnd(r), stability_raw: Rnd::rnd(r), war_support_raw: Rnd::rnd(r), convoys_raw: Rnd::rnd(r), peace_conference_participant: Rnd::rnd(r), manpower_residual: Rnd::rnd(r), border_land_doctrine_level: Rnd::rnd(r) } } }
impl Rnd for CampaignRow { fn rnd(r: &mut Random) -> Self { Self { id: Rnd::rnd(r), start: Rnd::rnd(r) } } }
impl Rnd for ClockRow { fn rnd(r: &mut Random) -> Self { Self { hour: Rnd::rnd(r), play_time: Rnd::rnd(r), play_session_started_at: Rnd::rnd(r), seed: Rnd::rnd(r), speed: Rnd::rnd(r), debug_current_ref_id: Rnd::rnd(r), unit: Rnd::rnd(r), order_index: Rnd::rnd(r), front_index: Rnd::rnd(r), theatre_index: Rnd::rnd(r), theater_group_index: Rnd::rnd(r), military_deployment_line_index: Rnd::rnd(r), military_deployment_conveyor_index: Rnd::rnd(r), equipment_variant_index: Rnd::rnd(r), country_leader_index: Rnd::rnd(r), navy_id: Rnd::rnd(r), land_combat_id: Rnd::rnd(r), multiplayer_random_count: Rnd::rnd(r), production_sample: Rnd::rnd(r), construction_sample: Rnd::rnd(r) } } }
impl Rnd for TemperatureContentRow { fn rnd(r: &mut Random) -> Self { Self { slot: Rnd::rnd(r), content: Rnd::rnd(r) } } }
impl Rnd for TemperatureFacts { fn rnd(r: &mut Random) -> Self { Self { provinces: Rnd::rnd(r), regions: Rnd::rnd(r), settings: Rnd::rnd(r) } } }
impl Rnd for TemperatureFactSettings { fn rnd(r: &mut Random) -> Self { Self { variation: Rnd::rnd(r), max_change: Rnd::rnd(r), smoothing: Rnd::rnd(r), change_smoothing: Rnd::rnd(r), provinces_per_update: Rnd::rnd(r), terrain: Rnd::rnd(r) } } }
impl Rnd for TemperatureFactTerrain { fn rnd(r: &mut Random) -> Self { Self { terrain: Rnd::rnd(r), value: Rnd::rnd(r) } } }
impl Rnd for TemperatureFactRegion { fn rnd(r: &mut Random) -> Self { Self { region: Rnd::rnd(r), periods: Rnd::rnd(r), refusal: Rnd::rnd(r) } } }
impl Rnd for TemperatureFactPeriod { fn rnd(r: &mut Random) -> Self { Self { start: Rnd::rnd(r), end: Rnd::rnd(r), minimum: Rnd::rnd(r), maximum: Rnd::rnd(r) } } }
impl Rnd for TemperatureFactProvince { fn rnd(r: &mut Random) -> Self { Self { active: Rnd::rnd(r), neighbours: Rnd::rnd(r), region: Rnd::rnd(r), terrain: Rnd::rnd(r), terrain_refusal: Rnd::rnd(r) } } }
impl Rnd for NavalSupremacyRow { fn rnd(r: &mut Random) -> Self { Self { region: Rnd::rnd(r), region_slot: Rnd::rnd(r), country: Rnd::rnd(r), current: Rnd::rnd(r), base_target: Rnd::rnd(r), target: Rnd::rnd(r), individual_ratio: Rnd::rnd(r), previous: Rnd::rnd(r), decline_from: Rnd::rnd(r) } } }
impl Rnd for WeatherProvinceRow { fn rnd(r: &mut Random) -> Self { Self { id: Rnd::rnd(r), snow: Rnd::rnd(r), permanent_snow: Rnd::rnd(r), display_snow: Rnd::rnd(r), display_mud: Rnd::rnd(r), raw_mud: Rnd::rnd(r), temperature: Rnd::rnd(r), clock: Rnd::rnd(r), display: Rnd::rnd(r), temperature_pass: Rnd::rnd(r), modifiers: Rnd::rnd(r), daylight: Rnd::rnd(r), static_modifiers: Rnd::rnd(r) } } }
impl Rnd for ProvinceStaticModifiers { fn rnd(r: &mut Random) -> Self { Self { entries: Rnd::rnd(r) } } }
impl Rnd for ProvinceStaticModifier { fn rnd(r: &mut Random) -> Self { Self { name: Rnd::rnd(r), days: Rnd::rnd(r) } } }
impl Rnd for WeatherDaylight { fn rnd(r: &mut Random) -> Self { Self { updated: Rnd::rnd(r), held: Rnd::rnd(r), held_feather: Rnd::rnd(r) } } }
impl Rnd for TemperaturePass { fn rnd(r: &mut Random) -> Self { Self { anchor: Rnd::rnd(r), cursor: Rnd::rnd(r), anchor_seed: Rnd::rnd(r), hours: Rnd::rnd(r), witness: Rnd::rnd(r) } } }
impl Rnd for WeatherDisplay { fn rnd(r: &mut Random) -> Self { Self { width: Rnd::rnd(r), height: Rnd::rnd(r), refresh_interval: Rnd::rnd(r), refresh_identity: Rnd::rnd(r), edges: Rnd::rnd(r) } } }
impl Rnd for DayNightClock { fn rnd(r: &mut Random) -> Self { Self { local_hour: Rnd::rnd(r), night_factor: Rnd::rnd(r), source: Rnd::rnd(r) } } }
impl Rnd for ProvinceTemperature { fn rnd(r: &mut Random) -> Self { Self { temperature: Rnd::rnd(r), drift: Rnd::rnd(r), staged: Rnd::rnd(r), working: Rnd::rnd(r) } } }
impl Rnd for WeatherRegionRow { fn rnd(r: &mut Random) -> Self { Self { id: Rnd::rnd(r), max_snow: Rnd::rnd(r), light_rain: Rnd::rnd(r), heavy_rain: Rnd::rnd(r), snow: Rnd::rnd(r), blizzard: Rnd::rnd(r), sandstorm: Rnd::rnd(r), arctic_water: Rnd::rnd(r), attack: Rnd::rnd(r), combat: Rnd::rnd(r), air_detection: Rnd::rnd(r), map_modifiers_known: Rnd::rnd(r), naval_detection: Rnd::rnd(r), air_attack: Rnd::rnd(r), air_defence: Rnd::rnd(r), air_efficiency: Rnd::rnd(r), custom_sea: Rnd::rnd(r) } } }
impl Rnd for RegionCombatWeather { fn rnd(r: &mut Random) -> Self { Self { army_attack_factor: Rnd::rnd(r), breakthrough_factor: Rnd::rnd(r), army_speed_factor: Rnd::rnd(r), army_attack_speed_factor: Rnd::rnd(r) } } }
impl Rnd for WeatherRegionAttackInputs { fn rnd(r: &mut Random) -> Self { Self { sample_hour: Rnd::rnd(r), attack: Rnd::rnd(r), breakthrough: Rnd::rnd(r) } } }
impl Rnd for TaskForceMissionRow { fn rnd(r: &mut Random) -> Self { Self { task_force: Rnd::rnd(r), owner: Rnd::rnd(r), current_region: Rnd::rnd(r), regions: Rnd::rnd(r) } } }
impl Rnd for NavalTransferUnitRow { fn rnd(r: &mut Random) -> Self { Self { transfer: Rnd::rnd(r), units: Rnd::rnd(r) } } }
impl Rnd for NavalCombatTransferRow { fn rnd(r: &mut Random) -> Self { Self { combat: Rnd::rnd(r), transfers: Rnd::rnd(r) } } }
impl Rnd for NavalProvinceCombatRow { fn rnd(r: &mut Random) -> Self { Self { province: Rnd::rnd(r), combats: Rnd::rnd(r), kinds: Rnd::rnd(r) } } }
impl Rnd for SunkShipsRow { fn rnd(r: &mut Random) -> Self { Self { entries: Rnd::rnd(r) } } }
impl Rnd for SunkShipEntry { fn rnd(r: &mut Random) -> Self { Self { ship_name: Rnd::rnd(r), attribution_name: Rnd::rnd(r), class_name: Rnd::rnd(r), attribution_class_name: Rnd::rnd(r), victim_country: Rnd::rnd(r), attacker_country: Rnd::rnd(r), sink_hour: Rnd::rnd(r), class_token: Rnd::rnd(r), attribution_class_token: Rnd::rnd(r), attribution_class_present: Rnd::rnd(r), model_level: Rnd::rnd(r), victim_equipment_variant: Rnd::rnd(r), damage_source_reference: Rnd::rnd(r), province: Rnd::rnd(r), province_present: Rnd::rnd(r), battle: Rnd::rnd(r), cause_record: Rnd::rnd(r), assisted_kill: Rnd::rnd(r) } } }
impl Rnd for NavalResultCountryRow { fn rnd(r: &mut Random) -> Self { Self { result: Rnd::rnd(r), country: Rnd::rnd(r), ordinal: Rnd::rnd(r), list: Rnd::rnd(r) } } }
impl Rnd for NavalResultMemberRow { fn rnd(r: &mut Random) -> Self { Self { result: Rnd::rnd(r), member: Rnd::rnd(r), presence_value: Rnd::rnd(r), ordinal: Rnd::rnd(r), side: Rnd::rnd(r) } } }
impl Rnd for NavalResultSourceRow { fn rnd(r: &mut Random) -> Self { Self { id: Rnd::rnd(r), game_hour: Rnd::rnd(r), result: Rnd::rnd(r), combat: Rnd::rnd(r), merged: Rnd::rnd(r), transient: Rnd::rnd(r), combat_created_hour: Rnd::rnd(r) } } }
impl Rnd for NavalResultRow { fn rnd(r: &mut Random) -> Self { Self { id: Rnd::rnd(r), province: Rnd::rnd(r), result_hour: Rnd::rnd(r), retire_hour: Rnd::rnd(r), category: Rnd::rnd(r), flag_a: Rnd::rnd(r), flag_b: Rnd::rnd(r), subtype: Rnd::rnd(r), readiness: Rnd::rnd(r), winning_side: Rnd::rnd(r), losing_side: Rnd::rnd(r), province_ordinal: Rnd::rnd(r) } } }
impl Rnd for SunkConvoyRow { fn rnd(r: &mut Random) -> Self { Self { month: Rnd::rnd(r), killer_country: Rnd::rnd(r), owner_country: Rnd::rnd(r), convoys: Rnd::rnd(r), ordinal: Rnd::rnd(r) } } }
impl Rnd for NavalRegionAccessRow { fn rnd(r: &mut Random) -> Self { Self { country: Rnd::rnd(r), region: Rnd::rnd(r), mode: Rnd::rnd(r) } } }
impl Rnd for NavalMineLevelRow { fn rnd(r: &mut Random) -> Self { Self { country: Rnd::rnd(r), region: Rnd::rnd(r), raw_mines: Rnd::rnd(r) } } }
impl Rnd for TaskForceMapMotionRow { fn rnd(r: &mut Random) -> Self { Self { task_force: Rnd::rnd(r), target: Rnd::rnd(r), combat_role: Rnd::rnd(r), path: Rnd::rnd(r), alternate_path: Rnd::rnd(r), movement_numerator: Rnd::rnd(r), retreat: Rnd::rnd(r), withdrawal: Rnd::rnd(r), naval_transfer: Rnd::rnd(r), combat_links: Rnd::rnd(r), fresh: Rnd::rnd(r) } } }
impl Rnd for FreshTaskForceCounterEta { fn rnd(r: &mut Random) -> Self { Self { sample_hour: Rnd::rnd(r), base_speed: Rnd::rnd(r), speed_modifier: Rnd::rnd(r), terrain_class: Rnd::rnd(r), modified_range: Rnd::rnd(r), exiled: Rnd::rnd(r), strategic_redeployment: Rnd::rnd(r) } } }
impl Rnd for WargoalTargetRow { fn rnd(r: &mut Random) -> Self { Self { country: Rnd::rnd(r), kind: Rnd::rnd(r), goal: Rnd::rnd(r), ordinal: Rnd::rnd(r), value: Rnd::rnd(r) } } }
impl Rnd for WargoalJustificationRow { fn rnd(r: &mut Random) -> Self { Self { country: Rnd::rnd(r), ordinal: Rnd::rnd(r), actor: Rnd::rnd(r), recipient: Rnd::rnd(r), goal_type: Rnd::rnd(r), total_cost_raw: Rnd::rnd(r), daily_cost_raw: Rnd::rnd(r), progress_raw: Rnd::rnd(r), start: Rnd::rnd(r), end: Rnd::rnd(r), pay_upfront: Rnd::rnd(r), threat_raw: Rnd::rnd(r) } } }
impl Rnd for CountryWargoalRow { fn rnd(r: &mut Random) -> Self { Self { country: Rnd::rnd(r), ordinal: Rnd::rnd(r), handle: Rnd::rnd(r), actor: Rnd::rnd(r), recipient: Rnd::rnd(r), goal_type: Rnd::rnd(r), name_token: Rnd::rnd(r), expires: Rnd::rnd(r) } } }
impl Rnd for WarLendLeaseHistoryRow { fn rnd(r: &mut Random) -> Self { Self { country: Rnd::rnd(r), target: Rnd::rnd(r), industry_sent: Rnd::rnd(r), fuel_sent: Rnd::rnd(r), industry_received: Rnd::rnd(r), fuel_received: Rnd::rnd(r) } } }
impl Rnd for WarCapturedProvinceRow { fn rnd(r: &mut Random) -> Self { Self { war_first: Rnd::rnd(r), war_second: Rnd::rnd(r), direction: Rnd::rnd(r), province: Rnd::rnd(r), credited: Rnd::rnd(r) } } }
impl Rnd for WarParticipationRow { fn rnd(r: &mut Random) -> Self { Self { war_first: Rnd::rnd(r), war_second: Rnd::rnd(r), direction: Rnd::rnd(r), first_country: Rnd::rnd(r), second_country: Rnd::rnd(r), equipment_damage: Rnd::rnd(r), province_capture: Rnd::rnd(r), air_damage: Rnd::rnd(r), strategic_bombing: Rnd::rnd(r), sunk_ships: Rnd::rnd(r), sunk_convoys: Rnd::rnd(r), casualties: Rnd::rnd(r), unknown_casualties: Rnd::rnd(r), lend_lease_sent: Rnd::rnd(r), lend_lease_received: Rnd::rnd(r) } } }
impl Rnd for WarNameRuleRow { fn rnd(r: &mut Random) -> Self { Self { index: Rnd::rnd(r), prefix: Rnd::rnd(r), viewpoint: Rnd::rnd(r) } } }
impl Rnd for WarOverviewCountryRow { fn rnd(r: &mut Random) -> Self { Self { country: Rnd::rnd(r), major: Rnd::rnd(r), divisions: Rnd::rnd(r), factories: Rnd::rnd(r), view_subject: Rnd::rnd(r), score_available: Rnd::rnd(r) } } }
impl Rnd for WarRelationGoalRow { fn rnd(r: &mut Random) -> Self { Self { owner: Rnd::rnd(r), relation_ordinal: Rnd::rnd(r), side: Rnd::rnd(r), ordinal: Rnd::rnd(r), handle: Rnd::rnd(r), resolved: Rnd::rnd(r), type_token: Rnd::rnd(r), actor: Rnd::rnd(r), recipient: Rnd::rnd(r), state_count: Rnd::rnd(r), first_state: Rnd::rnd(r), country_count: Rnd::rnd(r), first_country: Rnd::rnd(r) } } }
impl Rnd for WarOwnedRelationRow { fn rnd(r: &mut Random) -> Self { Self { owner: Rnd::rnd(r), ordinal: Rnd::rnd(r), first_country: Rnd::rnd(r), second_country: Rnd::rnd(r), retired: Rnd::rnd(r), first_goal_count: Rnd::rnd(r), second_goal_count: Rnd::rnd(r) } } }
impl Rnd for PeaceSettlementRow { fn rnd(r: &mut Random) -> Self { Self { sequence: Rnd::rnd(r), conference: Rnd::rnd(r), hour: Rnd::rnd(r), winners: Rnd::rnd(r), losers: Rnd::rnd(r), actions: Rnd::rnd(r), transfers: Rnd::rnd(r), subjects: Rnd::rnd(r), failure: Rnd::rnd(r), omitted: Rnd::rnd(r) } } }
impl Rnd for SettledPeaceSubject { fn rnd(r: &mut Random) -> Self { Self { overlord: Rnd::rnd(r), subject: Rnd::rnd(r) } } }
impl Rnd for SettledPeaceTransfer { fn rnd(r: &mut Random) -> Self { Self { state: Rnd::rnd(r), taker: Rnd::rnd(r), automatic: Rnd::rnd(r) } } }
impl Rnd for SettledPeaceAction { fn rnd(r: &mut Random) -> Self { Self { country: Rnd::rnd(r), turn: Rnd::rnd(r), ordinal: Rnd::rnd(r), token: Rnd::rnd(r), taker: Rnd::rnd(r), giver: Rnd::rnd(r), negotiator: Rnd::rnd(r), status: Rnd::rnd(r), cost: Rnd::rnd(r), form: Rnd::rnd(r), state: Rnd::rnd(r), flags: Rnd::rnd(r), country_operand: Rnd::rnd(r), puppet_auxiliary: Rnd::rnd(r), ship: Rnd::rnd(r), ratio: Rnd::rnd(r), name_key: Rnd::rnd(r), cached_name: Rnd::rnd(r) } } }
impl Rnd for GameScoreMultiplierRow { fn rnd(r: &mut Random) -> Self { Self { id: Rnd::rnd(r), total_raw: Rnd::rnd(r), total_error: Rnd::rnd(r), army_raw: Rnd::rnd(r), army_error: Rnd::rnd(r), navy_raw: Rnd::rnd(r), navy_error: Rnd::rnd(r), air_raw: Rnd::rnd(r), air_error: Rnd::rnd(r), industry_raw: Rnd::rnd(r), industry_error: Rnd::rnd(r), land_raw: Rnd::rnd(r), land_error: Rnd::rnd(r) } } }
impl Rnd for AirWingGameScoreStatsRow { fn rnd(r: &mut Random) -> Self { Self { id: Rnd::rnd(r), planes: Rnd::rnd(r), planes_error: Rnd::rnd(r), stat_raw: Rnd::rnd(r), stat_error: Rnd::rnd(r), mission_index: Rnd::rnd(r), mission_error: Rnd::rnd(r) } } }
impl Rnd for CountryGameScoreInputRow { fn rnd(r: &mut Random) -> Self { Self { country: Rnd::rnd(r), army_count: Rnd::rnd(r), army_error: Rnd::rnd(r), navy_count: Rnd::rnd(r), navy_error: Rnd::rnd(r), land_count: Rnd::rnd(r), land_error: Rnd::rnd(r), air_state: Rnd::rnd(r), air_error: Rnd::rnd(r), first_sites: Rnd::rnd(r), fleets: Rnd::rnd(r) } } }
impl Rnd for GameScoreFleetCount { fn rnd(r: &mut Random) -> Self { Self { fleet: Rnd::rnd(r), task_forces: Rnd::rnd(r), error: Rnd::rnd(r) } } }
impl Rnd for GameScoreAirSite { fn rnd(r: &mut Random) -> Self { Self { base: Rnd::rnd(r), access: Rnd::rnd(r), error: Rnd::rnd(r) } } }
impl Rnd for FactionGoalEntryRow { fn rnd(r: &mut Random) -> Self { Self { faction: Rnd::rnd(r), kind: Rnd::rnd(r), ordinal: Rnd::rnd(r), token: Rnd::rnd(r), status: Rnd::rnd(r), progress_raw: Rnd::rnd(r), active_sections: Rnd::rnd(r), date: Rnd::rnd(r), slots: Rnd::rnd(r) } } }
impl Rnd for FactionGoalStatusRow { fn rnd(r: &mut Random) -> Self { Self { faction: Rnd::rnd(r), manifest: Rnd::rnd(r) } } }
impl Rnd for FactionAdvisorModifierRow { fn rnd(r: &mut Random) -> Self { Self { faction: Rnd::rnd(r), slot: Rnd::rnd(r), ordinal: Rnd::rnd(r), kind: Rnd::rnd(r), country: Rnd::rnd(r), character: Rnd::rnd(r), date: Rnd::rnd(r), date_present: Rnd::rnd(r), name: Rnd::rnd(r), modifier: Rnd::rnd(r), raw: Rnd::rnd(r) } } }
impl Rnd for FactionResourceRow { fn rnd(r: &mut Random) -> Self { Self { faction: Rnd::rnd(r), ordinal: Rnd::rnd(r), token: Rnd::rnd(r), raw: Rnd::rnd(r) } } }
impl Rnd for FactionProjectionRow { fn rnd(r: &mut Random) -> Self { Self { faction: Rnd::rnd(r), projection_raw: Rnd::rnd(r), influence_raw: Rnd::rnd(r), effects_raw: Rnd::rnd(r), influence_phase: Rnd::rnd(r), influence_members: Rnd::rnd(r), influence_awards_raw: Rnd::rnd(r), rank_phase: Rnd::rnd(r), projection_phase: Rnd::rnd(r), influence_share_phase: Rnd::rnd(r), influence_accounts: Rnd::rnd(r), rank_members: Rnd::rnd(r) } } }
impl Rnd for FactionDoctrineRow { fn rnd(r: &mut Random) -> Self { Self { faction: Rnd::rnd(r), ordinal: Rnd::rnd(r), token: Rnd::rnd(r) } } }
impl Rnd for FactionMinimumUpgradeRow { fn rnd(r: &mut Random) -> Self { Self { faction: Rnd::rnd(r), ordinal: Rnd::rnd(r), group: Rnd::rnd(r), token: Rnd::rnd(r) } } }
impl Rnd for FactionResearchRow { fn rnd(r: &mut Random) -> Self { Self { faction: Rnd::rnd(r), ordinal: Rnd::rnd(r), scientist_base_raw: Rnd::rnd(r), countries: Rnd::rnd(r), bonus_raw: Rnd::rnd(r) } } }
impl Rnd for FactionAccountRow { fn rnd(r: &mut Random) -> Self { Self { contribution_subject_gain: Rnd::rnd(r), population_growth: Rnd::rnd(r), account: Rnd::rnd(r), kind: Rnd::rnd(r), ordinal: Rnd::rnd(r), statistic_raw: Rnd::rnd(r), country: Rnd::rnd(r), influence_numerator_raw: Rnd::rnd(r), influence_denominator_raw: Rnd::rnd(r), influence_refresh: Rnd::rnd(r), influence_faction: Rnd::rnd(r), influence_supplied: Rnd::rnd(r), influence_total_raw: Rnd::rnd(r), rank_derived: Rnd::rnd(r), rank_faction: Rnd::rnd(r), rank_input_raw: Rnd::rnd(r), rank_input_order: Rnd::rnd(r), rank_members: Rnd::rnd(r), projection_numerator_raw: Rnd::rnd(r), projection_denominator_raw: Rnd::rnd(r), projection_refresh: Rnd::rnd(r), influence_share_raw: Rnd::rnd(r), projection_share_raw: Rnd::rnd(r), projection_rank: Rnd::rnd(r), projection_derived: Rnd::rnd(r), initiative_raw: Rnd::rnd(r), initiative_product_raw: Rnd::rnd(r), initiative_steps: Rnd::rnd(r), contribution_raw: Rnd::rnd(r), contribution_gain_a_raw: Rnd::rnd(r), contribution_gain_b_raw: Rnd::rnd(r), previous_war_score_raw: Rnd::rnd(r), upgrade_groups: Rnd::rnd(r), upgrade_tokens: Rnd::rnd(r), completed_goals: Rnd::rnd(r) } } }
impl Rnd for FactionUnlockRow { fn rnd(r: &mut Random) -> Self { Self { faction: Rnd::rnd(r), research: Rnd::rnd(r), manpower: Rnd::rnd(r) } } }
impl Rnd for FactionManpowerRow { fn rnd(r: &mut Random) -> Self { Self { faction: Rnd::rnd(r), ordinal: Rnd::rnd(r), country: Rnd::rnd(r), value: Rnd::rnd(r) } } }
impl Rnd for FactionProgramRow { fn rnd(r: &mut Random) -> Self { Self { faction: Rnd::rnd(r), ordinal: Rnd::rnd(r), reference: Rnd::rnd(r) } } }
impl Rnd for FactionRuleRow { fn rnd(r: &mut Random) -> Self { Self { faction: Rnd::rnd(r), ordinal: Rnd::rnd(r), token: Rnd::rnd(r) } } }
impl Rnd for FactionVariableRow { fn rnd(r: &mut Random) -> Self { Self { faction: Rnd::rnd(r), ordinal: Rnd::rnd(r), name: Rnd::rnd(r), value_raw: Rnd::rnd(r), seed: Rnd::rnd(r) } } }
impl Rnd for DoctrineEquipmentBonusRow { fn rnd(r: &mut Random) -> Self { Self { slot: Rnd::rnd(r), ordinal: Rnd::rnd(r), id: Rnd::rnd(r), index: Rnd::rnd(r), equipment_bonus: Rnd::rnd(r) } } }
impl Rnd for DoctrineMasteryGrantRow { fn rnd(r: &mut Random) -> Self { Self { slot: Rnd::rnd(r), ordinal: Rnd::rnd(r), name: Rnd::rnd(r), relevant_tracks: Rnd::rnd(r), daily_mastery: Rnd::rnd(r), bonus: Rnd::rnd(r), days_at_anchor: Rnd::rnd(r), expiry_events_at_anchor: Rnd::rnd(r) } } }
impl Rnd for DoctrineTrackFilter { fn rnd(r: &mut Random) -> Self { Self { track: Rnd::rnd(r), folder: Rnd::rnd(r), grand_doctrine: Rnd::rnd(r), sub_doctrine: Rnd::rnd(r), track_index: Rnd::rnd(r) } } }
impl Rnd for DoctrineCostReductionRow { fn rnd(r: &mut Random) -> Self { Self { slot: Rnd::rnd(r), ordinal: Rnd::rnd(r), uses: Rnd::rnd(r), name: Rnd::rnd(r), cost_factor: Rnd::rnd(r), folder: Rnd::rnd(r) } } }
impl Rnd for DoctrineLeaderMasteryRow { fn rnd(r: &mut Random) -> Self { Self { slot: Rnd::rnd(r), folder: Rnd::rnd(r), track: Rnd::rnd(r), ordinal: Rnd::rnd(r), leader: Rnd::rnd(r), mastery: Rnd::rnd(r) } } }
impl Rnd for DoctrineTrackRow { fn rnd(r: &mut Random) -> Self { Self { slot: Rnd::rnd(r), folder: Rnd::rnd(r), ordinal: Rnd::rnd(r), sub_doctrine: Rnd::rnd(r), rewards: Rnd::rnd(r), mastery: Rnd::rnd(r), mastery_bank: Rnd::rnd(r), daily_mastery: Rnd::rnd(r), effective_daily_mastery: Rnd::rnd(r) } } }
impl Rnd for DoctrineFolderRow { fn rnd(r: &mut Random) -> Self { Self { slot: Rnd::rnd(r), ordinal: Rnd::rnd(r), folder: Rnd::rnd(r), grand_doctrine: Rnd::rnd(r), completed_subdoctrines: Rnd::rnd(r) } } }
impl Rnd for DoctrineCountryRow { fn rnd(r: &mut Random) -> Self { Self { slot: Rnd::rnd(r), country: Rnd::rnd(r), expiry_events: Rnd::rnd(r) } } }
impl Rnd for RaidIntelInputRow { fn rnd(r: &mut Random) -> Self { Self { country: Rnd::rnd(r), strategic_present: Rnd::rnd(r), country_defense: Rnd::rnd(r), defense_tree: Rnd::rnd(r), crypto_strength: Rnd::rnd(r), operatives: Rnd::rnd(r) } } }
impl Rnd for RaidCounterOperative { fn rnd(r: &mut Random) -> Self { Self { handle: Rnd::rnd(r), defense: Rnd::rnd(r), context: Rnd::rnd(r) } } }
impl Rnd for RaidAirScoreRow { fn rnd(r: &mut Random) -> Self { Self { country: Rnd::rnd(r), region: Rnd::rnd(r), friendly: Rnd::rnd(r), enemy: Rnd::rnd(r), impact: Rnd::rnd(r), friendly_missions: Rnd::rnd(r), enemy_missions: Rnd::rnd(r), air_spotting_scale: Rnd::rnd(r), menu: Rnd::rnd(r) } } }
impl Rnd for game_values::air_power::Menu { fn rnd(r: &mut Random) -> Self { Self { coverage: Rnd::rnd(r), reductions: Rnd::rnd(r), contributions: Rnd::rnd(r) } } }
impl Rnd for game_values::air_power::Contribution { fn rnd(r: &mut Random) -> Self { Self { country: Rnd::rnd(r), amount: Rnd::rnd(r) } } }
impl Rnd for AceRangeInputRow { fn rnd(r: &mut Random) -> Self { Self { canonical_slot: Rnd::rnd(r), ace: Rnd::rnd(r), wing: Rnd::rnd(r), alive: Rnd::rnd(r), range: Rnd::rnd(r), type_range: Rnd::rnd(r), normalization: Rnd::rnd(r), fuel_modifier: Rnd::rnd(r), combat_modifiers_known: Rnd::rnd(r), speed_modifier_raw: Rnd::rnd(r), attack_modifier_raw: Rnd::rnd(r), defence_modifier_raw: Rnd::rnd(r), type_speed_modifier_raw: Rnd::rnd(r), type_combat_flags: Rnd::rnd(r) } } }
impl Rnd for RaidAirSiteRow { fn rnd(r: &mut Random) -> Self { Self { canonical_slot: Rnd::rnd(r), ordinal: Rnd::rnd(r), list: Rnd::rnd(r), base: Rnd::rnd(r), container_capacity_raw: Rnd::rnd(r) } } }
impl Rnd for RaidCountryInputRow { fn rnd(r: &mut Random) -> Self { Self { canonical_slot: Rnd::rnd(r), volunteer_stockpile_planes: Rnd::rnd(r), air_range_factor: Rnd::rnd(r), naval_commando_range_factor: Rnd::rnd(r), autonomous: Rnd::rnd(r), convoy_reservations: Rnd::rnd(r) } } }
impl Rnd for RaidEquipmentRow { fn rnd(r: &mut Random) -> Self { Self { reference_type: Rnd::rnd(r), id: Rnd::rnd(r), phase: Rnd::rnd(r), end_hour: Rnd::rnd(r), variants: Rnd::rnd(r), amounts: Rnd::rnd(r), nukes: Rnd::rnd(r), archetype_tokens: Rnd::rnd(r), archetype_amounts: Rnd::rnd(r) } } }
impl Rnd for RaidSpeedInputRow { fn rnd(r: &mut Random) -> Self { Self { reference_type: Rnd::rnd(r), id: Rnd::rnd(r), phase: Rnd::rnd(r), outcome: Rnd::rnd(r), end_hour: Rnd::rnd(r), wing_max_speed: Rnd::rnd(r), army_max_speed: Rnd::rnd(r), transport_speeds: Rnd::rnd(r), transport_from_country: Rnd::rnd(r), transport_fallback: Rnd::rnd(r), ace_present: Rnd::rnd(r), ace_alive: Rnd::rnd(r), ace_speed: Rnd::rnd(r), ace_type_speed: Rnd::rnd(r), ace_wing_planes: Rnd::rnd(r), ace_owner: Rnd::rnd(r), wing_country: Rnd::rnd(r) } } }
impl Rnd for RaidPathDistanceRow { fn rnd(r: &mut Random) -> Self { Self { dispatcher: Rnd::rnd(r), source: Rnd::rnd(r), target: Rnd::rnd(r), distance: Rnd::rnd(r), ok: Rnd::rnd(r) } } }
impl Rnd for RaidPathDispatcher { fn rnd(r: &mut Random) -> Self { match r.next() % 2 { 0 => Self::Land, _ => Self::Naval } } }
impl Rnd for RaidCooldownRow { fn rnd(r: &mut Random) -> Self { Self { owner_slot: Rnd::rnd(r), ordinal: Rnd::rnd(r), raid_type: Rnd::rnd(r), scope: Rnd::rnd(r), days: Rnd::rnd(r) } } }
impl Rnd for RaidScope { fn rnd(r: &mut Random) -> Self { Self { province: Rnd::rnd(r), state: Rnd::rnd(r), leader_reference: Rnd::rnd(r), leader_province: Rnd::rnd(r), building_type: Rnd::rnd(r), building_location: Rnd::rnd(r), building_flags: Rnd::rnd(r), building_country: Rnd::rnd(r), leader_country: Rnd::rnd(r) } } }
impl Rnd for RaidTargetStatusRow { fn rnd(r: &mut Random) -> Self { Self { ordinal: Rnd::rnd(r), valid: Rnd::rnd(r), scope: Rnd::rnd(r), detected: Rnd::rnd(r) } } }
impl Rnd for RaidTargetRow { fn rnd(r: &mut Random) -> Self { Self { reference_type: Rnd::rnd(r), id: Rnd::rnd(r), scope: Rnd::rnd(r), raid_type: Rnd::rnd(r), detected: Rnd::rnd(r) } } }
impl Rnd for RaidRow { fn rnd(r: &mut Random) -> Self { Self { reference_type: Rnd::rnd(r), id: Rnd::rnd(r), parent_slot: Rnd::rnd(r), ordinal: Rnd::rnd(r), phase: Rnd::rnd(r), outcome: Rnd::rnd(r), source: Rnd::rnd(r), show_for: Rnd::rnd(r), unit: Rnd::rnd(r), air_wing: Rnd::rnd(r), travelled: Rnd::rnd(r), preparation_hours: Rnd::rnd(r), end_hour: Rnd::rnd(r), completion_country: Rnd::rnd(r), completion_recorded: Rnd::rnd(r) } } }
impl Rnd for RaidSource { fn rnd(r: &mut Random) -> Self { Self { kind: Rnd::rnd(r), kind_present: Rnd::rnd(r), province: Rnd::rnd(r), ship_reference_type: Rnd::rnd(r), ship_reference_id: Rnd::rnd(r), country: Rnd::rnd(r), building_type: Rnd::rnd(r), building_location: Rnd::rnd(r), building_country: Rnd::rnd(r) } } }
impl Rnd for RaidPlayerAllowedTypeRow { fn rnd(r: &mut Random) -> Self { Self { country: Rnd::rnd(r), allowed: Rnd::rnd(r) } } }
impl Rnd for RaidCountryRow { fn rnd(r: &mut Random) -> Self { Self { canonical_slot: Rnd::rnd(r), country: Rnd::rnd(r), eligible_types: Rnd::rnd(r), used_types: Rnd::rnd(r) } } }
impl Rnd for NukeRow { fn rnd(r: &mut Random) -> Self { Self { country: Rnd::rnd(r), nuke_type: Rnd::rnd(r), amount_raw: Rnd::rnd(r), ready: Rnd::rnd(r) } } }
impl Rnd for ProjectBreakthroughRow { fn rnd(r: &mut Random) -> Self { Self { owner: Rnd::rnd(r), specialization: Rnd::rnd(r), points: Rnd::rnd(r) } } }
impl Rnd for ProjectHistoryRow { fn rnd(r: &mut Random) -> Self { Self { owner: Rnd::rnd(r), project: Rnd::rnd(r), ordinal: Rnd::rnd(r), prototype_reward_handle: Rnd::rnd(r), option_handle: Rnd::rnd(r), date: Rnd::rnd(r), context: Rnd::rnd(r) } } }
impl Rnd for ProjectContext { fn rnd(r: &mut Random) -> Self { Self { province: Rnd::rnd(r), progress: Rnd::rnd(r), character_reference: Rnd::rnd(r), country_present: Rnd::rnd(r), country_reference: Rnd::rnd(r), scientist_present: Rnd::rnd(r), scientist_reference: Rnd::rnd(r), state_present: Rnd::rnd(r), state_reference: Rnd::rnd(r) } } }
impl Rnd for ProjectRow { fn rnd(r: &mut Random) -> Self { Self { owner: Rnd::rnd(r), local_id: Rnd::rnd(r), definition_id: Rnd::rnd(r), program_reference: Rnd::rnd(r), started: Rnd::rnd(r), completed: Rnd::rnd(r), state: Rnd::rnd(r), runtime: Rnd::rnd(r) } } }
impl Rnd for ProjectRuntime { fn rnd(r: &mut Random) -> Self { Self { pending_known: Rnd::rnd(r), pending_reward: Rnd::rnd(r), pending_ordinal: Rnd::rnd(r), variables: Rnd::rnd(r) } } }
impl Rnd for ProjectVariableStore { fn rnd(r: &mut Random) -> Self { Self { seed: Rnd::rnd(r), entries: Rnd::rnd(r) } } }
impl Rnd for ProjectVariable { fn rnd(r: &mut Random) -> Self { Self { name: Rnd::rnd(r), value_raw: Rnd::rnd(r) } } }
impl Rnd for ProjectState { fn rnd(r: &mut Random) -> Self { Self { current_offset: Rnd::rnd(r), state_enums: Rnd::rnd(r), not_completed: Rnd::rnd(r), phase_progress: Rnd::rnd(r), phase_target: Rnd::rnd(r), prototype_progress: Rnd::rnd(r), iterations: Rnd::rnd(r) } } }
impl Rnd for ProjectProgramRow { fn rnd(r: &mut Random) -> Self { Self { id: Rnd::rnd(r), owner: Rnd::rnd(r), province: Rnd::rnd(r), active_project: Rnd::rnd(r), scientist: Rnd::rnd(r), unread_rewards: Rnd::rnd(r), building: Rnd::rnd(r), assignments: Rnd::rnd(r), facility: Rnd::rnd(r) } } }
impl Rnd for ProjectFacilityOperand { fn rnd(r: &mut Random) -> Self { Self { kind: Rnd::rnd(r), scientist: Rnd::rnd(r), token: Rnd::rnd(r), key: Rnd::rnd(r), ordinal: Rnd::rnd(r), assignment: Rnd::rnd(r), raw: Rnd::rnd(r) } } }
impl Rnd for ProjectScientistAssignment { fn rnd(r: &mut Random) -> Self { Self { scientist: Rnd::rnd(r), target: Rnd::rnd(r), current: Rnd::rnd(r), timed: Rnd::rnd(r) } } }
impl Rnd for RaidFacilityRow { fn rnd(r: &mut Random) -> Self { Self { country: Rnd::rnd(r), ordinal: Rnd::rnd(r), id: Rnd::rnd(r), owner: Rnd::rnd(r), province: Rnd::rnd(r), active_project: Rnd::rnd(r), project_definition: Rnd::rnd(r) } } }
impl Rnd for RaidTooltipOperandRow { fn rnd(r: &mut Random) -> Self { Self { raid: Rnd::rnd(r), ordinal: Rnd::rnd(r), kind: Rnd::rnd(r), key: Rnd::rnd(r), raw: Rnd::rnd(r) } } }
impl Rnd for RadarCoverageRow { fn rnd(r: &mut Random) -> Self { Self { country: Rnd::rnd(r), ordinal: Rnd::rnd(r), state: Rnd::rnd(r), provinces: Rnd::rnd(r), radius: Rnd::rnd(r) } } }
impl Rnd for FacilityMapFlagRow { fn rnd(r: &mut Random) -> Self { Self { province: Rnd::rnd(r), flag: Rnd::rnd(r) } } }
impl Rnd for FloatingHarborDeploymentRow { fn rnd(r: &mut Random) -> Self { Self { country: Rnd::rnd(r), ordinal: Rnd::rnd(r), province: Rnd::rnd(r), status: Rnd::rnd(r) } } }
impl Rnd for BattleSoundRow { fn rnd(r: &mut Random) -> Self { Self { ordinal: Rnd::rnd(r), center_x: Rnd::rnd(r), center_z: Rnd::rnd(r), radius: Rnd::rnd(r), provinces: Rnd::rnd(r), sounding: Rnd::rnd(r), object: Rnd::rnd(r) } } }
impl Rnd for NavalBaseRow { fn rnd(r: &mut Random) -> Self { Self { province: Rnd::rnd(r), country: Rnd::rnd(r), level: Rnd::rnd(r), healthy_level: Rnd::rnd(r), countries: Rnd::rnd(r), countries_unreadable: Rnd::rnd(r), country_tags: Rnd::rnd(r) } } }
impl Rnd for ProvinceNameRow { fn rnd(r: &mut Random) -> Self { Self { province: Rnd::rnd(r), name: Rnd::rnd(r) } } }
impl Rnd for DivisionTemplateIconRow { fn rnd(r: &mut Random) -> Self { Self { manpower_exile: Rnd::rnd(r), template: Rnd::rnd(r), base_width: Rnd::rnd(r), priority_unit: Rnd::rnd(r), priority_unit_name: Rnd::rnd(r), custom_icon: Rnd::rnd(r), custom_icon_nato: Rnd::rnd(r), representative: Rnd::rnd(r), representative_local: Rnd::rnd(r), subunits: Rnd::rnd(r), country: Rnd::rnd(r), foreign_country: Rnd::rnd(r), model_category: Rnd::rnd(r), model_entity: Rnd::rnd(r), excluded_variants: Rnd::rnd(r), model_unreadable: Rnd::rnd(r), formation_division_count: Rnd::rnd(r), display_name: Rnd::rnd(r), grids: Rnd::rnd(r), layout: Rnd::rnd(r), settings: Rnd::rnd(r), speed_keys: Rnd::rnd(r) } } }
impl Rnd for TemplateSettings { fn rnd(r: &mut Random) -> Self { Self { roster_ordinal: Rnd::rnd(r), names_group: Rnd::rnd(r), priority: Rnd::rnd(r), is_army_hq: Rnd::rnd(r), locked: Rnd::rnd(r), obsolete: Rnd::rnd(r), obsolete_change_date: Rnd::rnd(r), force_allow_recruiting: Rnd::rnd(r), allow_new_equipment: Rnd::rnd(r), allow_foreign_equipment: Rnd::rnd(r), parent: Rnd::rnd(r), creator_country: Rnd::rnd(r), origin_type: Rnd::rnd(r), fake_intel: Rnd::rnd(r), division_cap: Rnd::rnd(r), equipment_niche: Rnd::rnd(r), role: Rnd::rnd(r), ai_role: Rnd::rnd(r), ai_role_fallback: Rnd::rnd(r), total_manpower: Rnd::rnd(r), command_power_cost: Rnd::rnd(r), training_time: Rnd::rnd(r), forbidden_equipment: Rnd::rnd(r) } } }
impl Rnd for TemplateLayout { fn rnd(r: &mut Random) -> Self { Self { regiments: Rnd::rnd(r), support: Rnd::rnd(r), regimental_support: Rnd::rnd(r) } } }
impl Rnd for TemplateGrid { fn rnd(r: &mut Random) -> Self { Self { columns: Rnd::rnd(r), rows: Rnd::rnd(r), cells: Rnd::rnd(r) } } }
impl Rnd for TemplateCell { fn rnd(r: &mut Random) -> Self { Self { token: Rnd::rnd(r), local: Rnd::rnd(r), occupied: Rnd::rnd(r) } } }
impl Rnd for TemplateGrids { fn rnd(r: &mut Random) -> Self { Self { regiments: Rnd::rnd(r), support: Rnd::rnd(r), regimental_support: Rnd::rnd(r) } } }
impl Rnd for TemplateSubunit { fn rnd(r: &mut Random) -> Self { Self { token: Rnd::rnd(r), local: Rnd::rnd(r), count: Rnd::rnd(r) } } }
impl Rnd for TemplateDisplayName { fn rnd(r: &mut Random) -> Self { Self { sample_hour: Rnd::rnd(r), value: Rnd::rnd(r) } } }
impl Rnd for StateVisibilityRow { fn rnd(r: &mut Random) -> Self { Self { state: Rnd::rnd(r), country: Rnd::rnd(r), network_modifier: Rnd::rnd(r) } } }
impl Rnd for CountryVisibilityRow { fn rnd(r: &mut Random) -> Self { Self { country: Rnd::rnd(r), unit_modifier: Rnd::rnd(r) } } }
impl Rnd for SimulationFeatureRow { fn rnd(r: &mut Random) -> Self { Self { dlc_mask: Rnd::rnd(r), human_ai: Rnd::rnd(r), state_array_len: Rnd::rnd(r), weather_suspend: Rnd::rnd(r), instant_decisions: Rnd::rnd(r), runtime_scalars: Rnd::rnd(r), movement_defines: Rnd::rnd(r) } } }
impl Rnd for MovementDefines { fn rnd(r: &mut Random) -> Self { Self { out_of_supply_speed: Rnd::rnd(r), retreat_speed: Rnd::rnd(r), withdrawal_speed: Rnd::rnd(r), out_of_fuel_speed: Rnd::rnd(r), fuel_capacity_scale: Rnd::rnd(r), supply_days: Rnd::rnd(r), supply_grace: Rnd::rnd(r), air_speed: Rnd::rnd(r), air_defense_denominator: Rnd::rnd(r), air_defense_reduction: Rnd::rnd(r), out_of_supply_attrition: Rnd::rnd(r) } } }
impl Rnd for PoliticalRuntimeScalars { fn rnd(r: &mut Random) -> Self { Self { sample_hour: Rnd::rnd(r), river_small: Rnd::rnd(r), river_large: Rnd::rnd(r), night: Rnd::rnd(r), fort: Rnd::rnd(r), move_strength_threshold: Rnd::rnd(r), move_organisation_threshold: Rnd::rnd(r) } } }
impl Rnd for LandUnitOrderRow { fn rnd(r: &mut Random) -> Self { Self { units: Rnd::rnd(r) } } }
impl Rnd for LocalPlayerRow { fn rnd(r: &mut Random) -> Self { Self { country: Rnd::rnd(r), observer_country: Rnd::rnd(r) } } }
impl Rnd for LeaderPortraitPathRow { fn rnd(r: &mut Random) -> Self { Self { leader: Rnd::rnd(r), country: Rnd::rnd(r), tag_reference: Rnd::rnd(r), tag: Rnd::rnd(r) } } }
impl Rnd for OrdersGroupCounterInputRow { fn rnd(r: &mut Random) -> Self { Self { group: Rnd::rnd(r), withdrawing: Rnd::rnd(r), hq_distance: Rnd::rnd(r), leader_enroute_days: Rnd::rnd(r), border_war_presence: Rnd::rnd(r), invasion_source_distance: Rnd::rnd(r), hq_nearest_front: Rnd::rnd(r), template_context: Rnd::rnd(r), attack: Rnd::rnd(r), commander_attack: Rnd::rnd(r), commander_movement: Rnd::rnd(r) } } }
impl Rnd for CommanderMovementStats { fn rnd(r: &mut Random) -> Self { Self { terrain: Rnd::rnd(r) } } }
impl Rnd for CommanderAttackStats { fn rnd(r: &mut Random) -> Self { Self { leader: Rnd::rnd(r), terrain: Rnd::rnd(r), fort: Rnd::rnd(r), river: Rnd::rnd(r), snow: Rnd::rnd(r), night: Rnd::rnd(r) } } }
impl Rnd for OrdersGroupAttackInputs { fn rnd(r: &mut Random) -> Self { Self { sample_hour: Rnd::rnd(r), commander: Rnd::rnd(r) } } }
impl Rnd for CommanderAttackInputs { fn rnd(r: &mut Random) -> Self { Self { leader: Rnd::rnd(r), fort: Rnd::rnd(r), river: Rnd::rnd(r), snow: Rnd::rnd(r), night: Rnd::rnd(r), terrain: Rnd::rnd(r) } } }
impl Rnd for AttackTerrain { fn rnd(r: &mut Random) -> Self { Self { terrain: Rnd::rnd(r), attack: Rnd::rnd(r) } } }
impl Rnd for TemplateHqContext { fn rnd(r: &mut Random) -> Self { Self { target: Rnd::rnd(r), deployed: Rnd::rnd(r), queued: Rnd::rnd(r), deployment: Rnd::rnd(r), equipment: Rnd::rnd(r), required: Rnd::rnd(r) } } }
impl Rnd for HqRequirement { fn rnd(r: &mut Random) -> Self { Self { token: Rnd::rnd(r), amount: Rnd::rnd(r) } } }
impl Rnd for HqEquipment { fn rnd(r: &mut Random) -> Self { Self { variant: Rnd::rnd(r), amount: Rnd::rnd(r) } } }
impl Rnd for HqDeployment { fn rnd(r: &mut Random) -> Self { Self { country: Rnd::rnd(r), priority: Rnd::rnd(r), allow_zero: Rnd::rnd(r), assembled_manpower: Rnd::rnd(r), requested_manpower: Rnd::rnd(r), order: Rnd::rnd(r), requisitioned: Rnd::rnd(r) } } }
impl Rnd for ReservedCountryNamingRow { fn rnd(r: &mut Random) -> Self { Self { tag: Rnd::rnd(r), name_tag: Rnd::rnd(r), cosmetic_tag: Rnd::rnd(r), leader_ideology: Rnd::rnd(r), group: Rnd::rnd(r), overlord: Rnd::rnd(r), autonomy: Rnd::rnd(r), built: Rnd::rnd(r), original_tag: Rnd::rnd(r), original_tag_reference: Rnd::rnd(r), original_tag_buckets: Rnd::rnd(r), country_array: Rnd::rnd(r), owned_state_count: Rnd::rnd(r), dynamic_tag_boundary: Rnd::rnd(r), faction: Rnd::rnd(r), movement: Rnd::rnd(r), land_theatre_count: Rnd::rnd(r), launch_sources: Rnd::rnd(r), reverse_visibility: Rnd::rnd(r), country_intel_sample: Rnd::rnd(r), attack: Rnd::rnd(r), raw_country_observations: Rnd::rnd(r), transport_mission_inputs: Rnd::rnd(r) } } }
impl Rnd for CountryAttackInputs { fn rnd(r: &mut Random) -> Self { Self { sample_hour: Rnd::rnd(r), land_night_attack: Rnd::rnd(r), land_bunker_effectiveness_factor: Rnd::rnd(r) } } }
impl Rnd for ReservedReverseVisibilityInputs { fn rnd(r: &mut Random) -> Self { Self { sample_hour: Rnd::rnd(r), cells: Rnd::rnd(r) } } }
impl Rnd for ReverseZeroVisibilityInputs { fn rnd(r: &mut Random) -> Self { Self { target: Rnd::rnd(r), war: Rnd::rnd(r), subject: Rnd::rnd(r), military_access: Rnd::rnd(r) } } }
impl Rnd for ZeroSubjectInputs { fn rnd(r: &mut Random) -> Self { Self { relation_type: Rnd::rnd(r), parties: Rnd::rnd(r) } } }
impl Rnd for ReservedLaunchSources { fn rnd(r: &mut Random) -> Self { Self { sample_hour: Rnd::rnd(r), naval_bases: Rnd::rnd(r), owned_states: Rnd::rnd(r) } } }
impl Rnd for LaunchNavalBases { fn rnd(r: &mut Random) -> Self { match r.next() % 3 { 0 => Self::Unavailable, 1 => Self::Bases(Rnd::rnd(r)), _ => Self::NativeNull } } }
impl Rnd for LaunchNavalBase { fn rnd(r: &mut Random) -> Self { Self { base_province: Rnd::rnd(r), country: Rnd::rnd(r) } } }
impl Rnd for CountryCounterInputRow { fn rnd(r: &mut Random) -> Self { Self { sent_expeditionaries: Rnd::rnd(r), country: Rnd::rnd(r), recruitment_modifiers: Rnd::rnd(r), pride_of_the_fleet: Rnd::rnd(r), owned_state_count: Rnd::rnd(r), controlled_state_count: Rnd::rnd(r), first_division: Rnd::rnd(r), owned_states: Rnd::rnd(r), controlled_states: Rnd::rnd(r), core_states: Rnd::rnd(r), army_leaders: Rnd::rnd(r), navy_leaders: Rnd::rnd(r), mio_policies: Rnd::rnd(r), neighbors: Rnd::rnd(r), co_belligerents: Rnd::rnd(r), mines_effect_reduction: Rnd::rnd(r), naval_detection: Rnd::rnd(r), zero_war: Rnd::rnd(r), movement: Rnd::rnd(r), zero_subject: Rnd::rnd(r), pride_name: Rnd::rnd(r), forward_visibility: Rnd::rnd(r), attack: Rnd::rnd(r), directed_wars: Rnd::rnd(r), attack_modifiers: Rnd::rnd(r), movement_modifiers: Rnd::rnd(r), air_modifiers: Rnd::rnd(r), air_combat_modifiers_known: Rnd::rnd(r), air_superiority_efficiency: Rnd::rnd(r), air_intercept_efficiency: Rnd::rnd(r), air_cas_efficiency: Rnd::rnd(r), air_nav_efficiency: Rnd::rnd(r), air_attack_factor: Rnd::rnd(r), air_defence_factor: Rnd::rnd(r), air_strategic_bomber_defence_factor: Rnd::rnd(r), combat_width_factor: Rnd::rnd(r) } } }
impl Rnd for CountryMovementModifiers { fn rnd(r: &mut Random) -> Self { Self { army_speed_factor: Rnd::rnd(r), army_armor_speed_factor: Rnd::rnd(r), attrition: Rnd::rnd(r), winter_attrition_factor: Rnd::rnd(r), heat_attrition_factor: Rnd::rnd(r), out_of_supply_factor: Rnd::rnd(r), special_forces_out_of_supply_factor: Rnd::rnd(r), army_attack_speed_factor: Rnd::rnd(r), army_retreat_speed_factor: Rnd::rnd(r) } } }
impl Rnd for CountryAttackModifiers { fn rnd(r: &mut Random) -> Self { Self { land_night_attack: Rnd::rnd(r), land_bunker_effectiveness_factor: Rnd::rnd(r) } } }
impl Rnd for DirectedWars { fn rnd(r: &mut Random) -> Self { Self { sample_hour: Rnd::rnd(r), receiver_raw_id: Rnd::rnd(r), receiver_slot: Rnd::rnd(r), matrix_count: Rnd::rnd(r), complete_active_domain: Rnd::rnd(r), cells: Rnd::rnd(r), refused_slots: Rnd::rnd(r) } } }
impl Rnd for WarCell { fn rnd(r: &mut Random) -> Self { Self { target_slot: Rnd::rnd(r), active: Rnd::rnd(r) } } }
impl Rnd for FleetCounterInputRow { fn rnd(r: &mut Random) -> Self { Self { fleet: Rnd::rnd(r), red: Rnd::rnd(r), green: Rnd::rnd(r), blue: Rnd::rnd(r), alpha: Rnd::rnd(r), mission_region_count: Rnd::rnd(r), mission_regions: Rnd::rnd(r), task_forces: Rnd::rnd(r) } } }
impl Rnd for RailwayGunCounterInputRow { fn rnd(r: &mut Random) -> Self { Self { gun: Rnd::rnd(r), roster_owner: Rnd::rnd(r), expeditionary_owner: Rnd::rnd(r), logical_owner: Rnd::rnd(r), province: Rnd::rnd(r), naval_transfer: Rnd::rnd(r), transfer_action_status: Rnd::rnd(r), exiled: Rnd::rnd(r), retreat: Rnd::rnd(r), strategic_redeployment: Rnd::rnd(r), reference_entry_count: Rnd::rnd(r), assignee_group: Rnd::rnd(r), subunit_token: Rnd::rnd(r), current_strength: Rnd::rnd(r), maximum_strength: Rnd::rnd(r), received_supply_ratio: Rnd::rnd(r), railway_building_level: Rnd::rnd(r), target: Rnd::rnd(r), combat_role: Rnd::rnd(r), combat_province: Rnd::rnd(r), combat_count: Rnd::rnd(r), attacking: Rnd::rnd(r), ordinary_path: Rnd::rnd(r), alternate_path: Rnd::rnd(r), name: Rnd::rnd(r), eta: Rnd::rnd(r), supply: Rnd::rnd(r), withdrawal: Rnd::rnd(r), fresh: Rnd::rnd(r), combat_references: Rnd::rnd(r), transport: Rnd::rnd(r), theatre: Rnd::rnd(r), queued_actions: Rnd::rnd(r) } } }
impl Rnd for UnitCombatReferences { fn rnd(r: &mut Random) -> Self { Self { sample_hour: Rnd::rnd(r), entries: Rnd::rnd(r) } } }
impl Rnd for FreshRailwayCounterEta { fn rnd(r: &mut Random) -> Self { Self { sample_hour: Rnd::rnd(r), maximum_speed: Rnd::rnd(r), land_supply_factor: Rnd::rnd(r), orders_group: Rnd::rnd(r) } } }
impl Rnd for UnitSupplyInputs { fn rnd(r: &mut Random) -> Self { Self { asked: Rnd::rnd(r), received: Rnd::rnd(r), from_state: Rnd::rnd(r), air_drops: Rnd::rnd(r), disruption: Rnd::rnd(r), division_demand: Rnd::rnd(r), airplane_demand: Rnd::rnd(r), ship_demand: Rnd::rnd(r), origins: Rnd::rnd(r) } } }
impl Rnd for UnitSupplyOrigin { fn rnd(r: &mut Random) -> Self { Self { province: Rnd::rnd(r), requested: Rnd::rnd(r), received: Rnd::rnd(r) } } }
impl Rnd for UnitSupplyDemand { fn rnd(r: &mut Random) -> Self { Self { count: Rnd::rnd(r), value: Rnd::rnd(r) } } }
impl Rnd for RailwayGunEtaOperands { fn rnd(r: &mut Random) -> Self { Self { numerator: Rnd::rnd(r), current_speed: Rnd::rnd(r) } } }
impl Rnd for TaskForceCounterInputRow { fn rnd(r: &mut Random) -> Self { Self { task_force: Rnd::rnd(r), is_in_regions: Rnd::rnd(r), running_away: Rnd::rnd(r), engagement_rule: Rnd::rnd(r), mission_region_count: Rnd::rnd(r), bombardment_region: Rnd::rnd(r), repair_parent: Rnd::rnd(r), detached_activity: Rnd::rnd(r), repair_last_mission: Rnd::rnd(r), received_supply_ratio: Rnd::rnd(r), attached_headquarters: Rnd::rnd(r), name: Rnd::rnd(r), supply: Rnd::rnd(r), port_mission: Rnd::rnd(r) } } }
impl Rnd for NavalPortMissionInputs { fn rnd(r: &mut Random) -> Self { Self { sample_hour: Rnd::rnd(r), searching: Rnd::rnd(r), engagement_target: Rnd::rnd(r), avoided_ship_types: Rnd::rnd(r) } } }
impl Rnd for NavalEngagementTarget { fn rnd(r: &mut Random) -> Self { Self { reference: Rnd::rnd(r), resolves: Rnd::rnd(r) } } }
impl Rnd for NavalSearcher { fn rnd(r: &mut Random) -> Self { Self { reference: Rnd::rnd(r), resolves: Rnd::rnd(r), roster_owner: Rnd::rnd(r) } } }
impl Rnd for LeaderPortraitRow { fn rnd(r: &mut Random) -> Self { Self { leader: Rnd::rnd(r), character: Rnd::rnd(r), portrait_c0: Rnd::rnd(r), portrait_e0: Rnd::rnd(r), portrait_100: Rnd::rnd(r) } } }
impl Rnd for CharacterPortraitRow { fn rnd(r: &mut Random) -> Self { Self { character: Rnd::rnd(r), portraits: Rnd::rnd(r) } } }
impl Rnd for CharacterPortrait { fn rnd(r: &mut Random) -> Self { Self { category: Rnd::rnd(r), size: Rnd::rnd(r), is_set: Rnd::rnd(r), kind: Rnd::rnd(r), identity: Rnd::rnd(r) } } }
impl Rnd for ProvinceUnitOrderRow { fn rnd(r: &mut Random) -> Self { Self { province: Rnd::rnd(r), mixed: Rnd::rnd(r), naval: Rnd::rnd(r) } } }
impl Rnd for ShipModelRow { fn rnd(r: &mut Random) -> Self { Self { ship: Rnd::rnd(r), variant: Rnd::rnd(r), hull_sprite: Rnd::rnd(r), fallback_sprite: Rnd::rnd(r), model_number: Rnd::rnd(r), formation_flags: Rnd::rnd(r), counter: Rnd::rnd(r), subunit_index: Rnd::rnd(r), strike: Rnd::rnd(r), hull_variant: Rnd::rnd(r), has_criticals: Rnd::rnd(r), air_capacity_kind: Rnd::rnd(r), naval_power: Rnd::rnd(r) } } }
impl Rnd for HullVariantInputs { fn rnd(r: &mut Random) -> Self { Self { definition_index: Rnd::rnd(r), module_count: Rnd::rnd(r), upgrade_level_sum: Rnd::rnd(r), module_priority_sum: Rnd::rnd(r), version: Rnd::rnd(r), organisation_marker: Rnd::rnd(r) } } }
impl Rnd for ShipCounterInputs { fn rnd(r: &mut Random) -> Self { Self { roster_ordinal: Rnd::rnd(r), definition_valid: Rnd::rnd(r), carrier_air_base: Rnd::rnd(r), maximum_strength: Rnd::rnd(r), anti_air_base: Rnd::rnd(r), maximum_organisation: Rnd::rnd(r), positive_equipment_flags: Rnd::rnd(r) } } }
impl Rnd for ArmyIconInputRow { fn rnd(r: &mut Random) -> Self { Self { division: Rnd::rnd(r), separate_counter: Rnd::rnd(r), alternate_template: Rnd::rnd(r) } } }
impl Rnd for CountryAppearanceRow { fn rnd(r: &mut Random) -> Self { Self { country: Rnd::rnd(r), subjects: Rnd::rnd(r), red: Rnd::rnd(r), green: Rnd::rnd(r), blue: Rnd::rnd(r), alpha: Rnd::rnd(r), cosmetic_tag: Rnd::rnd(r), name_tag: Rnd::rnd(r), leader_ideology: Rnd::rnd(r), overlord: Rnd::rnd(r), graphical_culture: Rnd::rnd(r), graphical_culture_2d: Rnd::rnd(r), leader_character: Rnd::rnd(r), old_name: Rnd::rnd(r), old_adjective: Rnd::rnd(r), old_definite_name: Rnd::rnd(r), ui_red: Rnd::rnd(r), ui_green: Rnd::rnd(r), ui_blue: Rnd::rnd(r), ui_alpha: Rnd::rnd(r), original_tag: Rnd::rnd(r), original_tag_reference: Rnd::rnd(r), transport_convoys: Rnd::rnd(r) } } }
impl Rnd for RelationTupleRow { fn rnd(r: &mut Random) -> Self { Self { owner_country: Rnd::rnd(r), target_country: Rnd::rnd(r), type_id: Rnd::rnd(r), ordinal: Rnd::rnd(r), first_country: Rnd::rnd(r), second_country: Rnd::rnd(r), start_hour: Rnd::rnd(r), end_hour: Rnd::rnd(r), cancel: Rnd::rnd(r), retired: Rnd::rnd(r) } } }
impl Rnd for RelationOpinionRow { fn rnd(r: &mut Random) -> Self { Self { owner_country: Rnd::rnd(r), target_country: Rnd::rnd(r), opinion: Rnd::rnd(r) } } }
impl Rnd for IncomingDiplomaticActionRow { fn rnd(r: &mut Random) -> Self { Self { country: Rnd::rnd(r), ordinal: Rnd::rnd(r), handle: Rnd::rnd(r), status: Rnd::rnd(r), action_type: Rnd::rnd(r), actor: Rnd::rnd(r), original_actor: Rnd::rnd(r), recipient: Rnd::rnd(r), original_recipient: Rnd::rnd(r), hour: Rnd::rnd(r), last_command_hour: Rnd::rnd(r) } } }
impl Rnd for ThreatCountryAggregateRow { fn rnd(r: &mut Random) -> Self { Self { country_slot: Rnd::rnd(r), total_raw: Rnd::rnd(r) } } }
impl Rnd for ThreatSourceRow { fn rnd(r: &mut Random) -> Self { Self { ordinal: Rnd::rnd(r), country: Rnd::rnd(r), second_country: Rnd::rnd(r), current_raw: Rnd::rnd(r), final_raw: Rnd::rnd(r), daily_raw: Rnd::rnd(r), date: Rnd::rnd(r), reason: Rnd::rnd(r) } } }
impl Rnd for WorldTensionRow { fn rnd(r: &mut Random) -> Self { Self { total_raw: Rnd::rnd(r), source_count: Rnd::rnd(r), country_aggregate_count: Rnd::rnd(r) } } }
impl Rnd for CountryStabilityLineRow { fn rnd(r: &mut Random) -> Self { Self { country: Rnd::rnd(r), line: Rnd::rnd(r), key: Rnd::rnd(r), kind: Rnd::rnd(r), identity: Rnd::rnd(r), identity_id: Rnd::rnd(r), secondary: Rnd::rnd(r), value: Rnd::rnd(r), text: Rnd::rnd(r) } } }
impl Rnd for CountryStabilityInputRow { fn rnd(r: &mut Random) -> Self { Self { country: Rnd::rnd(r), recruitment_ratio: Rnd::rnd(r), exile_host: Rnd::rnd(r), exile_legitimacy: Rnd::rnd(r), exile_leaders: Rnd::rnd(r), exile_manpower: Rnd::rnd(r), exile_manpower_cap: Rnd::rnd(r), stability_raw: Rnd::rnd(r), war_support_raw: Rnd::rnd(r), at_war: Rnd::rnd(r), offensive_war: Rnd::rnd(r), defensive_war: Rnd::rnd(r), ruling_party_popularity_raw: Rnd::rnd(r), propaganda_stability_q15: Rnd::rnd(r), coastal_protection_stability_raw: Rnd::rnd(r), bombing_war_support_q15: Rnd::rnd(r), heroes_war_support_q15: Rnd::rnd(r), convoys_war_support_q15: Rnd::rnd(r), propaganda_war_support_q15: Rnd::rnd(r), interception_sum_raw: Rnd::rnd(r), world_tension_raw: Rnd::rnd(r), base_stability_war_factor: Rnd::rnd(r), base_stability_party_popularity_factor: Rnd::rnd(r), min_stability: Rnd::rnd(r), max_stability: Rnd::rnd(r), war_support_offensive_war: Rnd::rnd(r), war_support_defensive_war: Rnd::rnd(r), war_support_tension_impact: Rnd::rnd(r), min_war_support: Rnd::rnd(r), max_war_support: Rnd::rnd(r), interception_war_support_scale_q15: Rnd::rnd(r), interception_bombing_war_support_impact: Rnd::rnd(r), base_max_command_power: Rnd::rnd(r), stability_factor: Rnd::rnd(r), party_popularity_stability_factor: Rnd::rnd(r), war_stability_factor: Rnd::rnd(r), offensive_war_stability_factor: Rnd::rnd(r), defensive_war_stability_factor: Rnd::rnd(r), war_support_factor: Rnd::rnd(r), stability_weekly: Rnd::rnd(r), war_support_weekly: Rnd::rnd(r), keys: Rnd::rnd(r), children: Rnd::rnd(r), language: Rnd::rnd(r) } } }
impl Rnd for ModifierDefinitionRow { fn rnd(r: &mut Random) -> Self { Self { index: Rnd::rnd(r), token: Rnd::rnd(r), name_key: Rnd::rnd(r), postfix_key: Rnd::rnd(r), argument: Rnd::rnd(r), flags: Rnd::rnd(r), category_mask: Rnd::rnd(r), feature_selector: Rnd::rnd(r), precision: Rnd::rnd(r), eligibility: Rnd::rnd(r) } } }
impl Rnd for LexicalTokenRow { fn rnd(r: &mut Random) -> Self { Self { token: Rnd::rnd(r), literal: Rnd::rnd(r) } } }
impl Rnd for PeaceConferenceRow { fn rnd(r: &mut Random) -> Self { Self { id: Rnd::rnd(r), ordinal: Rnd::rnd(r), current_turn: Rnd::rnd(r), finalized: Rnd::rnd(r) } } }
impl Rnd for CountryCommandPowerRow { fn rnd(r: &mut Random) -> Self { Self { canonical_slot: Rnd::rnd(r), allocated_command_power_raw: Rnd::rnd(r), max_command_power: Rnd::rnd(r), max_command_power_factor: Rnd::rnd(r), ace_effectiveness_factor: Rnd::rnd(r), air_ace_bonuses_factor: Rnd::rnd(r) } } }
impl Rnd for StateDynamicModifierRow { fn rnd(r: &mut Random) -> Self { Self { state: Rnd::rnd(r), ordinal: Rnd::rnd(r), token: Rnd::rnd(r), scope_country: Rnd::rnd(r), scope_state: Rnd::rnd(r) } } }
impl Rnd for StateCoreRow { fn rnd(r: &mut Random) -> Self { Self { state: Rnd::rnd(r), cores: Rnd::rnd(r), claims: Rnd::rnd(r), strategic_locations: Rnd::rnd(r), province_strategic_locations: Rnd::rnd(r) } } }
impl Rnd for CountryCivilWarRow { fn rnd(r: &mut Random) -> Self { Self { country: Rnd::rnd(r), ordinal: Rnd::rnd(r), target: Rnd::rnd(r) } } }
impl Rnd for PartyLeaderRow { fn rnd(r: &mut Random) -> Self { Self { country: Rnd::rnd(r), party: Rnd::rnd(r), ordinal: Rnd::rnd(r), character: Rnd::rnd(r), role: Rnd::rnd(r), leader_id: Rnd::rnd(r) } } }
impl Rnd for GlobalSavedEventTargetRow { fn rnd(r: &mut Random) -> Self { Self { ordinal: Rnd::rnd(r), name: Rnd::rnd(r), state: Rnd::rnd(r), country: Rnd::rnd(r), character: Rnd::rnd(r), live: Rnd::rnd(r), character_leader: Rnd::rnd(r) } } }
impl Rnd for ScriptVariableValueRow { fn rnd(r: &mut Random) -> Self { Self { scope_kind: Rnd::rnd(r), scope_id: Rnd::rnd(r), var_id: Rnd::rnd(r), value_raw: Rnd::rnd(r) } } }
impl Rnd for ScriptVariableNameRow { fn rnd(r: &mut Random) -> Self { Self { id: Rnd::rnd(r), name: Rnd::rnd(r) } } }
impl Rnd for ScriptVariablesRow { fn rnd(r: &mut Random) -> Self { Self { scope_kind: Rnd::rnd(r), scope_id: Rnd::rnd(r), entries: Rnd::rnd(r), seed: Rnd::rnd(r) } } }
impl Rnd for ScriptVariableEntry { fn rnd(r: &mut Random) -> Self { Self { name: Rnd::rnd(r), value_raw: Rnd::rnd(r) } } }
impl Rnd for ScriptFlagRow { fn rnd(r: &mut Random) -> Self { Self { scope_kind: Rnd::rnd(r), scope_id: Rnd::rnd(r), token: Rnd::rnd(r), set_hour: Rnd::rnd(r), value: Rnd::rnd(r), remaining_days: Rnd::rnd(r) } } }
impl Rnd for AutonomyRow { fn rnd(r: &mut Random) -> Self { Self { subject: Rnd::rnd(r), score: Rnd::rnd(r), lower_score: Rnd::rnd(r), upper_score: Rnd::rnd(r), last_modified_bits: Rnd::rnd(r), state: Rnd::rnd(r), previous: Rnd::rnd(r), next: Rnd::rnd(r) } } }
impl Rnd for SubjectRow { fn rnd(r: &mut Random) -> Self { Self { overlord: Rnd::rnd(r), subject: Rnd::rnd(r), start_hour: Rnd::rnd(r), end_hour: Rnd::rnd(r), cancel: Rnd::rnd(r), autonomy_ratio: Rnd::rnd(r), state: Rnd::rnd(r) } } }
impl Rnd for CapitulationRow { fn rnd(r: &mut Random) -> Self { Self { country: Rnd::rnd(r), capitulated: Rnd::rnd(r), capitulated_hour: Rnd::rnd(r), last_surrender_hour: Rnd::rnd(r), faction_join_hour: Rnd::rnd(r), legitimacy_raw: Rnd::rnd(r), exile_army_leaders: Rnd::rnd(r), war_goal_recipients: Rnd::rnd(r), cached_held_core_weight: Rnd::rnd(r), cached_total_core_weight: Rnd::rnd(r), cached_held_territory_weight: Rnd::rnd(r), cached_total_territory_weight: Rnd::rnd(r), surrender_limit_modifier: Rnd::rnd(r), forced_surrender_limit_modifier: Rnd::rnd(r), max_surrender_limit_offset: Rnd::rnd(r), selected_collaboration: Rnd::rnd(r) } } }
impl Rnd for CountryCollaborationRow { fn rnd(r: &mut Random) -> Self { Self { source: Rnd::rnd(r), target: Rnd::rnd(r), progress: Rnd::rnd(r) } } }
impl Rnd for StateResistanceRow { fn rnd(r: &mut Random) -> Self { Self { state: Rnd::rnd(r), country: Rnd::rnd(r), level: Rnd::rnd(r), speed: Rnd::rnd(r), compliance: Rnd::rnd(r), compliance_speed: Rnd::rnd(r), active: Rnd::rnd(r), hover: Rnd::rnd(r), modifier_sources: Rnd::rnd(r), map: Rnd::rnd(r) } } }
impl Rnd for game_values::occupation_map::Markers { fn rnd(r: &mut Random) -> Self { Self { stored_target: Rnd::rnd(r), core_country: Rnd::rnd(r), resistance: Rnd::rnd(r), compliance: Rnd::rnd(r) } } }
impl Rnd for OccupationModifierSource { fn rnd(r: &mut Random) -> Self { Self { section: Rnd::rnd(r), source: Rnd::rnd(r), key: Rnd::rnd(r), total: Rnd::rnd(r), nodes: Rnd::rnd(r), failure: Rnd::rnd(r) } } }
impl Rnd for OccupationHover { fn rnd(r: &mut Random) -> Self { Self { exile_host: Rnd::rnd(r), legitimacy: Rnd::rnd(r), flow_from: Rnd::rnd(r), flow: Rnd::rnd(r), gain_ratio: Rnd::rnd(r), added: Rnd::rnd(r), resistance_effects: Rnd::rnd(r), compliance_effects: Rnd::rnd(r), resistance_extra: Rnd::rnd(r), compliance_extra: Rnd::rnd(r) } } }
impl Rnd for game_values::occupation_effect::EffectExtra { fn rnd(r: &mut Random) -> Self { Self { child_sources: Rnd::rnd(r), custom_tooltips: Rnd::rnd(r) } } }
impl Rnd for OccupationEffect { fn rnd(r: &mut Random) -> Self { Self { key: Rnd::rnd(r), value: Rnd::rnd(r) } } }
impl Rnd for OccupationAddedTarget { fn rnd(r: &mut Random) -> Self { Self { value: Rnd::rnd(r), controller: Rnd::rnd(r), occupied: Rnd::rnd(r), localisation: Rnd::rnd(r) } } }
impl Rnd for CountryOccupationReserveManpowerRow { fn rnd(r: &mut Random) -> Self { Self { country: Rnd::rnd(r), ordinal: Rnd::rnd(r), source_country: Rnd::rnd(r), amount: Rnd::rnd(r) } } }
impl Rnd for StateAssignedManpowerRow { fn rnd(r: &mut Random) -> Self { Self { controller: Rnd::rnd(r), occupied: Rnd::rnd(r), state: Rnd::rnd(r), ordinal: Rnd::rnd(r), source_country: Rnd::rnd(r), amount: Rnd::rnd(r) } } }
impl Rnd for StateGarrisonRow { fn rnd(r: &mut Random) -> Self { Self { controller: Rnd::rnd(r), occupied: Rnd::rnd(r), state: Rnd::rnd(r), required_manpower: Rnd::rnd(r), strength_ratio: Rnd::rnd(r), garrison_required: Rnd::rnd(r), serialized_flag: Rnd::rnd(r), equipment: Rnd::rnd(r) } } }
impl Rnd for GarrisonEquipmentInputs { fn rnd(r: &mut Random) -> Self { Self { rows: Rnd::rnd(r), failure: Rnd::rnd(r) } } }
impl Rnd for GarrisonEquipment { fn rnd(r: &mut Random) -> Self { Self { equipment_token: Rnd::rnd(r), archetype_token: Rnd::rnd(r), archetype_active: Rnd::rnd(r), required_raw: Rnd::rnd(r), required_lookup_raw: Rnd::rnd(r), allocated_raw: Rnd::rnd(r), weight_raw: Rnd::rnd(r) } } }
impl Rnd for StateOccupationLawRow { fn rnd(r: &mut Random) -> Self { Self { controller: Rnd::rnd(r), occupied: Rnd::rnd(r), state: Rnd::rnd(r), name: Rnd::rnd(r) } } }
impl Rnd for OccupationSettingsRow { fn rnd(r: &mut Random) -> Self { Self { country: Rnd::rnd(r), garrison_template: Rnd::rnd(r), default_law_present: Rnd::rnd(r), law: Rnd::rnd(r), occupied: Rnd::rnd(r), group_laws: Rnd::rnd(r), fallback_law: Rnd::rnd(r) } } }
impl Rnd for OccupationGroupLaw { fn rnd(r: &mut Random) -> Self { Self { occupied: Rnd::rnd(r), scope_country: Rnd::rnd(r), law: Rnd::rnd(r) } } }
impl Rnd for CountryExperienceRow { fn rnd(r: &mut Random) -> Self { Self { country: Rnd::rnd(r), army_raw: Rnd::rnd(r), army_daily_raw: Rnd::rnd(r), army_daily_training_raw: Rnd::rnd(r), navy_raw: Rnd::rnd(r), navy_daily_raw: Rnd::rnd(r), navy_daily_training_raw: Rnd::rnd(r), air_raw: Rnd::rnd(r), air_daily_raw: Rnd::rnd(r), armies_for_training_raw: Rnd::rnd(r) } } }
impl Rnd for CountryExperienceGainRow { fn rnd(r: &mut Random) -> Self { Self { country: Rnd::rnd(r), instance: Rnd::rnd(r), complete: Rnd::rnd(r), army_raw: Rnd::rnd(r), navy_raw: Rnd::rnd(r), air_raw: Rnd::rnd(r) } } }
impl Rnd for PowerBalanceOverrideRow { fn rnd(r: &mut Random) -> Self { Self { record: Rnd::rnd(r), ordinal: Rnd::rnd(r), side: Rnd::rnd(r), gfx: Rnd::rnd(r) } } }
impl Rnd for PowerBalanceRangeRow { fn rnd(r: &mut Random) -> Self { Self { record: Rnd::rnd(r), ordinal: Rnd::rnd(r), identity: Rnd::rnd(r) } } }
impl Rnd for PowerBalanceMemberRow { fn rnd(r: &mut Random) -> Self { Self { record: Rnd::rnd(r), ordinal: Rnd::rnd(r), country: Rnd::rnd(r), daily_raw: Rnd::rnd(r), weekly_raw: Rnd::rnd(r), daily_present: Rnd::rnd(r), weekly_present: Rnd::rnd(r), daily_flags: Rnd::rnd(r), weekly_flags: Rnd::rnd(r) } } }
impl Rnd for PowerBalanceRow { fn rnd(r: &mut Random) -> Self { Self { ordinal: Rnd::rnd(r), value_raw: Rnd::rnd(r), balance: Rnd::rnd(r), left: Rnd::rnd(r), right: Rnd::rnd(r), trending: Rnd::rnd(r), active_range: Rnd::rnd(r) } } }
impl Rnd for TechSharingMemberRow { fn rnd(r: &mut Random) -> Self { Self { group: Rnd::rnd(r), ordinal: Rnd::rnd(r), country: Rnd::rnd(r), bonus: Rnd::rnd(r) } } }
impl Rnd for TechSharingGroupRow { fn rnd(r: &mut Random) -> Self { Self { id: Rnd::rnd(r), base_bonus: Rnd::rnd(r), member_count: Rnd::rnd(r) } } }
impl Rnd for DynamicModifierRow { fn rnd(r: &mut Random) -> Self { Self { country: Rnd::rnd(r), ordinal: Rnd::rnd(r), scope_country: Rnd::rnd(r), scope_state: Rnd::rnd(r), days_remaining: Rnd::rnd(r), enabled: Rnd::rnd(r), token: Rnd::rnd(r), values: Rnd::rnd(r) } } }
impl Rnd for DecisionRow { fn rnd(r: &mut Random) -> Self { Self { country: Rnd::rnd(r), container: Rnd::rnd(r), ordinal: Rnd::rnd(r), token: Rnd::rnd(r), days: Rnd::rnd(r), lifecycle: Rnd::rnd(r), target_kind: Rnd::rnd(r), country_target: Rnd::rnd(r), numeric_target: Rnd::rnd(r), ignore: Rnd::rnd(r), description_seed: Rnd::rnd(r) } } }
impl Rnd for DecisionCountsRow { fn rnd(r: &mut Random) -> Self { Self { country: Rnd::rnd(r), taken: Rnd::rnd(r), re_enable: Rnd::rnd(r), remove: Rnd::rnd(r), timed: Rnd::rnd(r), targeted_timed: Rnd::rnd(r), targeted: Rnd::rnd(r) } } }
impl Rnd for DecisionRandomItemRow { fn rnd(r: &mut Random) -> Self { Self { country: Rnd::rnd(r), ordinal: Rnd::rnd(r), token: Rnd::rnd(r), count: Rnd::rnd(r), target: Rnd::rnd(r) } } }
impl Rnd for TimedIdeaRow { fn rnd(r: &mut Random) -> Self { Self { country: Rnd::rnd(r), ordinal: Rnd::rnd(r), token: Rnd::rnd(r), days: Rnd::rnd(r) } } }
impl Rnd for ActiveIdeaRow { fn rnd(r: &mut Random) -> Self { Self { country: Rnd::rnd(r), ordinal: Rnd::rnd(r), token: Rnd::rnd(r) } } }
impl Rnd for PoliticalPartyRow { fn rnd(r: &mut Random) -> Self { Self { country: Rnd::rnd(r), id: Rnd::rnd(r), popularity: Rnd::rnd(r), is_ruling: Rnd::rnd(r), token: Rnd::rnd(r), tag: Rnd::rnd(r), name_default: Rnd::rnd(r), name: Rnd::rnd(r), long_name: Rnd::rnd(r) } } }
impl Rnd for PoliticsRow { fn rnd(r: &mut Random) -> Self { Self { country: Rnd::rnd(r), last_election: Rnd::rnd(r), election_frequency: Rnd::rnd(r), elections_allowed: Rnd::rnd(r), capital: Rnd::rnd(r), ruling_party: Rnd::rnd(r), original_capital: Rnd::rnd(r), has_elections: Rnd::rnd(r), election_interval: Rnd::rnd(r), next_election_cache: Rnd::rnd(r) } } }
impl Rnd for TechnologyDefinitionRow { fn rnd(r: &mut Random) -> Self { Self { technology_handle: Rnd::rnd(r), database_index: Rnd::rnd(r), year: Rnd::rnd(r), max_level: Rnd::rnd(r), research_cost_raw: Rnd::rnd(r), id: Rnd::rnd(r) } } }
impl Rnd for ResearchSlotRow { fn rnd(r: &mut Random) -> Self { Self { country: Rnd::rnd(r), index: Rnd::rnd(r), technology_handle: Rnd::rnd(r), technology_present: Rnd::rnd(r), research_speed_raw: Rnd::rnd(r), banked_days_raw: Rnd::rnd(r), applied_days_raw: Rnd::rnd(r), database_index: Rnd::rnd(r) } } }
impl Rnd for ResearchTechnologyRow { fn rnd(r: &mut Random) -> Self { Self { country: Rnd::rnd(r), technology_handle: Rnd::rnd(r), database_index: Rnd::rnd(r), applied_bonus_count: Rnd::rnd(r), classifier: Rnd::rnd(r), level: Rnd::rnd(r), researched: Rnd::rnd(r), progress_raw: Rnd::rnd(r), ahead_reduction_years_raw: Rnd::rnd(r) } } }
impl Rnd for CompletedFocusRow { fn rnd(r: &mut Random) -> Self { Self { country: Rnd::rnd(r), ordinal: Rnd::rnd(r), token: Rnd::rnd(r) } } }
impl Rnd for FocusRow { fn rnd(r: &mut Random) -> Self { Self { country: Rnd::rnd(r), tree: Rnd::rnd(r), current: Rnd::rnd(r), continuous: Rnd::rnd(r), progress: Rnd::rnd(r), paused: Rnd::rnd(r), completed_count: Rnd::rnd(r) } } }
impl Rnd for StateFlagRow { fn rnd(r: &mut Random) -> Self { Self { state: Rnd::rnd(r), demilitarized: Rnd::rnd(r), border_conflict_active: Rnd::rnd(r), border_conflict_countries: Rnd::rnd(r) } } }
impl Rnd for CountryWarRow { fn rnd(r: &mut Random) -> Self { Self { country: Rnd::rnd(r), can_occupy_non_war: Rnd::rnd(r), enemies_read: Rnd::rnd(r), enemies: Rnd::rnd(r), ordered: Rnd::rnd(r) } } }
impl Rnd for OrderedEnemyInputs { fn rnd(r: &mut Random) -> Self { Self { sample_hour: Rnd::rnd(r), entries: Rnd::rnd(r) } } }
impl Rnd for BorderConflictRow { fn rnd(r: &mut Random) -> Self { Self { province: Rnd::rnd(r), groups: Rnd::rnd(r) } } }
impl Rnd for RelationLinkRow { fn rnd(r: &mut Random) -> Self { Self { country: Rnd::rnd(r), target_index: Rnd::rnd(r), links: Rnd::rnd(r), transport_subject: Rnd::rnd(r) } } }
impl Rnd for TransportSubjectAccess { fn rnd(r: &mut Random) -> Self { Self { sample_hour: Rnd::rnd(r), complete_owner: Rnd::rnd(r), target_raw: Rnd::rnd(r), subject: Rnd::rnd(r) } } }
impl Rnd for SliceReadRow { fn rnd(r: &mut Random) -> Self { Self { table: Rnd::rnd(r), owner: Rnd::rnd(r), sample_hour: Rnd::rnd(r) } } }
impl Rnd for ResearchAppliedBonusRow { fn rnd(r: &mut Random) -> Self { Self { country: Rnd::rnd(r), index: Rnd::rnd(r), ordinal: Rnd::rnd(r), technology_handle: Rnd::rnd(r), id: Rnd::rnd(r), resolved: Rnd::rnd(r), name: Rnd::rnd(r), ahead_reduction_raw: Rnd::rnd(r), speed_bonus_raw: Rnd::rnd(r), cost_reduction_raw: Rnd::rnd(r) } } }
impl Rnd for ResearchInputRow { fn rnd(r: &mut Random) -> Self { Self { country: Rnd::rnd(r), index: Rnd::rnd(r), technology_handle: Rnd::rnd(r), technology_present: Rnd::rnd(r), token: Rnd::rnd(r), classifier: Rnd::rnd(r), level: Rnd::rnd(r), progress_raw: Rnd::rnd(r), cost_raw: Rnd::rnd(r), cost_scale_raw: Rnd::rnd(r), cost_debug: Rnd::rnd(r), research_speed_raw: Rnd::rnd(r), banked_days_raw: Rnd::rnd(r), applied_days_raw: Rnd::rnd(r), ahead_reduction_raw: Rnd::rnd(r), speed_bonus_raw: Rnd::rnd(r), bonus_count: Rnd::rnd(r), database_index: Rnd::rnd(r) } } }
impl Rnd for ResearchModifierRow { fn rnd(r: &mut Random) -> Self { Self { country: Rnd::rnd(r), index: Rnd::rnd(r), ordinal: Rnd::rnd(r), technology_handle: Rnd::rnd(r), kind: Rnd::rnd(r), raw: Rnd::rnd(r), auxiliary: Rnd::rnd(r), count: Rnd::rnd(r), source_id: Rnd::rnd(r), name: Rnd::rnd(r) } } }
impl Rnd for OwnedWargoalRow { fn rnd(r: &mut Random) -> Self { Self { country: Rnd::rnd(r), ordinal: Rnd::rnd(r), recipient: Rnd::rnd(r), goal_type: Rnd::rnd(r), states: Rnd::rnd(r) } } }
impl Rnd for PoliticsCaptureCoverageRow { fn rnd(r: &mut Random) -> Self { Self { country: Rnd::rnd(r), instance: Rnd::rnd(r), epoch: Rnd::rnd(r), since_hour: Rnd::rnd(r), through_hour: Rnd::rnd(r), streams: Rnd::rnd(r) } } }
impl Rnd for GovernmentChangeRow { fn rnd(r: &mut Random) -> Self { Self { country: Rnd::rnd(r), instance: Rnd::rnd(r), sequence: Rnd::rnd(r), epoch: Rnd::rnd(r), hour: Rnd::rnd(r), before_party: Rnd::rnd(r), after_party: Rnd::rnd(r), before_ideology: Rnd::rnd(r), after_ideology: Rnd::rnd(r), cause: Rnd::rnd(r), actor_country: Rnd::rnd(r), origin_kind: Rnd::rnd(r), origin_token: Rnd::rnd(r), origin_key: Rnd::rnd(r), site: Rnd::rnd(r) } } }
impl Rnd for CountryPowerDailyCostRow { fn rnd(r: &mut Random) -> Self { Self { country: Rnd::rnd(r), instance: Rnd::rnd(r), ordinal: Rnd::rnd(r), epoch: Rnd::rnd(r), day_hour: Rnd::rnd(r), pp_sequence: Rnd::rnd(r), component: Rnd::rnd(r), cost_raw: Rnd::rnd(r), cause: Rnd::rnd(r), site: Rnd::rnd(r), identity: Rnd::rnd(r) } } }
impl Rnd for PowerIdentity { fn rnd(r: &mut Random) -> Self { Self { action: Rnd::rnd(r), item_token: Rnd::rnd(r), item_key: Rnd::rnd(r), slot_key: Rnd::rnd(r), character: Rnd::rnd(r), object_kind: Rnd::rnd(r), object_reference: Rnd::rnd(r), target_country: Rnd::rnd(r), target_state: Rnd::rnd(r), target_region: Rnd::rnd(r), origin_kind: Rnd::rnd(r), origin_token: Rnd::rnd(r), origin_key: Rnd::rnd(r) } } }
impl Rnd for CountryPowerChangeRow { fn rnd(r: &mut Random) -> Self { Self { country: Rnd::rnd(r), instance: Rnd::rnd(r), sequence: Rnd::rnd(r), epoch: Rnd::rnd(r), hour: Rnd::rnd(r), currency: Rnd::rnd(r), operation: Rnd::rnd(r), balance_before_raw: Rnd::rnd(r), balance_after_raw: Rnd::rnd(r), requested_delta_raw: Rnd::rnd(r), cause: Rnd::rnd(r), site: Rnd::rnd(r), identity: Rnd::rnd(r), realized_delta_raw: Rnd::rnd(r) } } }
impl Rnd for CountryPowerDailyRow { fn rnd(r: &mut Random) -> Self { Self { country: Rnd::rnd(r), instance: Rnd::rnd(r), epoch: Rnd::rnd(r), day_hour: Rnd::rnd(r), pp_gross_gain_raw: Rnd::rnd(r), pp_cost_raw: Rnd::rnd(r), pp_net_gain_raw: Rnd::rnd(r), pp_realized_delta_raw: Rnd::rnd(r), pp_sequence: Rnd::rnd(r), cp_gain_raw: Rnd::rnd(r), cp_realized_delta_raw: Rnd::rnd(r), cp_sequence: Rnd::rnd(r) } } }
impl Rnd for TransportRiskShipsRow { fn rnd(r: &mut Random) -> Self { Self { receiver: Rnd::rnd(r) } } }
impl Rnd for TransportReceiverShips { fn rnd(r: &mut Random) -> Self { Self { task_force: Rnd::rnd(r), count: Rnd::rnd(r), ships: Rnd::rnd(r) } } }
impl Rnd for TransportRiskShip { fn rnd(r: &mut Random) -> Self { Self { ship: Rnd::rnd(r), class: Rnd::rnd(r), formation_flags: Rnd::rnd(r), positive_equipment_flags: Rnd::rnd(r), carrier_air_base: Rnd::rnd(r) } } }
impl Rnd for TransportAirRegionRow { fn rnd(r: &mut Random) -> Self { Self { root: Rnd::rnd(r), ordinal: Rnd::rnd(r), region: Rnd::rnd(r) } } }
impl Rnd for TransportAirRegion { fn rnd(r: &mut Random) -> Self { Self { region: Rnd::rnd(r), count: Rnd::rnd(r), missions: Rnd::rnd(r) } } }
impl Rnd for TransportAirMission { fn rnd(r: &mut Random) -> Self { Self { wing: Rnd::rnd(r), current_type: Rnd::rnd(r), aircraft: Rnd::rnd(r), disruption: Rnd::rnd(r), detection_13: Rnd::rnd(r), detection_14: Rnd::rnd(r), normalization: Rnd::rnd(r) } } }
impl Rnd for TransportAirNormalization { fn rnd(r: &mut Random) -> Self { Self { attack: Rnd::rnd(r), defence: Rnd::rnd(r), speed: Rnd::rnd(r), enabled_missions: Rnd::rnd(r), wing: Rnd::rnd(r), country: Rnd::rnd(r), ace: Rnd::rnd(r), environment: Rnd::rnd(r), night_stat: Rnd::rnd(r), base_region: Rnd::rnd(r), carrier_mission: Rnd::rnd(r) } } }
impl Rnd for TransportAirEnvironment { fn rnd(r: &mut Random) -> Self { Self { weather: Rnd::rnd(r), night_factor: Rnd::rnd(r), night: Rnd::rnd(r), target_region: Rnd::rnd(r) } } }
impl Rnd for TransportAirAce { fn rnd(r: &mut Random) -> Self { Self { assigned_aircraft: Rnd::rnd(r), modifiers: Rnd::rnd(r), type_modifiers: Rnd::rnd(r), owner_effectiveness: Rnd::rnd(r), combat: Rnd::rnd(r) } } }
impl Rnd for TransportAirCombatModifier { fn rnd(r: &mut Random) -> Self { Self { lane: Rnd::rnd(r), raw: Rnd::rnd(r) } } }
impl Rnd for TransportAirModifiers { fn rnd(r: &mut Random) -> Self { Self { direct: Rnd::rnd(r), positive: Rnd::rnd(r), effective: Rnd::rnd(r) } } }
impl Rnd for TransportAirRootRow { fn rnd(r: &mut Random) -> Self { Self { ordinal: Rnd::rnd(r), country: Rnd::rnd(r), slot: Rnd::rnd(r), present: Rnd::rnd(r), regions: Rnd::rnd(r), factors: Rnd::rnd(r) } } }
impl Rnd for TransportSpottingRegionRow { fn rnd(r: &mut Random) -> Self { Self { ordinal: Rnd::rnd(r), region: Rnd::rnd(r) } } }
impl Rnd for TransportSpottingRegion { fn rnd(r: &mut Random) -> Self { Self { region_id: Rnd::rnd(r), runtime_slot: Rnd::rnd(r), signed_province_count: Rnd::rnd(r), sample: Rnd::rnd(r), weather_detection: Rnd::rnd(r), air_environment: Rnd::rnd(r) } } }
impl Rnd for TransportSpottingOwnerRow { fn rnd(r: &mut Random) -> Self { Self { owner_slot: Rnd::rnd(r), occurrence: Rnd::rnd(r), owner_raw_id: Rnd::rnd(r), target_owned_states: Rnd::rnd(r), radar: Rnd::rnd(r), navy_intel: Rnd::rnd(r) } } }
impl Rnd for SpottingNavyIntel { fn rnd(r: &mut Random) -> Self { Self { owner_raw_id: Rnd::rnd(r), owner_slot: Rnd::rnd(r), signed_count: Rnd::rnd(r), lanes: Rnd::rnd(r) } } }
impl Rnd for SpottingLanes { fn rnd(r: &mut Random) -> Self { match r.next() % 2 { 0 => Self::Copied(Rnd::rnd(r)), _ => Self::CountryIntel } } }
impl Rnd for TransportRadarCounts { fn rnd(r: &mut Random) -> Self { Self { signed_count: Rnd::rnd(r), counts: Rnd::rnd(r) } } }
impl Rnd for TransportSearchRegionRow { fn rnd(r: &mut Random) -> Self { Self { ordinal: Rnd::rnd(r), region: Rnd::rnd(r) } } }
impl Rnd for TransportNavalRegion { fn rnd(r: &mut Random) -> Self { Self { position: Rnd::rnd(r), edges: Rnd::rnd(r) } } }
impl Rnd for TransportNavalEdge { fn rnd(r: &mut Random) -> Self { Self { to: Rnd::rnd(r), flags: Rnd::rnd(r), unrestricted: Rnd::rnd(r), rules: Rnd::rnd(r) } } }
impl Rnd for TransportReceiverRow { fn rnd(r: &mut Random) -> Self { Self { receiver: Rnd::rnd(r) } } }
impl Rnd for TransportMissionReceiver { fn rnd(r: &mut Random) -> Self { Self { task_force: Rnd::rnd(r), mission_owner: Rnd::rnd(r), logical_owner: Rnd::rnd(r), in_regions: Rnd::rnd(r), combat_references: Rnd::rnd(r), combined_detection: Rnd::rnd(r), detection_cache: Rnd::rnd(r), received_supply_ratio: Rnd::rnd(r), risk: Rnd::rnd(r) } } }
impl Rnd for TransportReceiverRisk { fn rnd(r: &mut Random) -> Self { Self { coordination: Rnd::rnd(r), spotting_chance: Rnd::rnd(r), night_spotting_chance: Rnd::rnd(r), visibility: Rnd::rnd(r), speed_base: Rnd::rnd(r), speed_modifier: Rnd::rnd(r), terrain_class: Rnd::rnd(r), stats: Rnd::rnd(r), roster_owner: Rnd::rnd(r), location: Rnd::rnd(r), region: Rnd::rnd(r), location_controller: Rnd::rnd(r), detached_activity: Rnd::rnd(r), ship_count: Rnd::rnd(r), targeted_spotting_modifier: Rnd::rnd(r), actual_terrain_speed: Rnd::rnd(r) } } }
impl Rnd for TransportTaskForceStats { fn rnd(r: &mut Random) -> Self { Self { detection_138: Rnd::rnd(r), visibility_148: Rnd::rnd(r), visibility_150: Rnd::rnd(r), carrier_detection_160: Rnd::rnd(r) } } }
impl Rnd for TransportLedgerRow { fn rnd(r: &mut Random) -> Self { Self { navy: Rnd::rnd(r), region: Rnd::rnd(r), occurrences: Rnd::rnd(r) } } }
impl Rnd for TransportNavyRow { fn rnd(r: &mut Random) -> Self { Self { ordinal: Rnd::rnd(r), slot: Rnd::rnd(r), present: Rnd::rnd(r), region_slots: Rnd::rnd(r), ledgers: Rnd::rnd(r), access_modes: Rnd::rnd(r) } } }
impl Rnd for ReservedNearestBaseRow { fn rnd(r: &mut Random) -> Self { Self { slot: Rnd::rnd(r), province: Rnd::rnd(r), base: Rnd::rnd(r) } } }
impl Rnd for ReservedNearestNavyRow { fn rnd(r: &mut Random) -> Self { Self { slot: Rnd::rnd(r), present: Rnd::rnd(r), provinces: Rnd::rnd(r) } } }
impl Rnd for NavalPatrolMissionInputRow { fn rnd(r: &mut Random) -> Self { Self { task_force: Rnd::rnd(r), target: Rnd::rnd(r), target_live: Rnd::rnd(r), progress: Rnd::rnd(r), chance: Rnd::rnd(r), surface_detection: Rnd::rnd(r), carrier_detection: Rnd::rnd(r), local_detection_known: Rnd::rnd(r), local_detection: Rnd::rnd(r), weather_detection_known: Rnd::rnd(r), weather_detection: Rnd::rnd(r), leader: Rnd::rnd(r), headquarters_known: Rnd::rnd(r), headquarters: Rnd::rnd(r), surface_visibility: Rnd::rnd(r), submarine_visibility: Rnd::rnd(r), formation_class: Rnd::rnd(r), radar_cache: Rnd::rnd(r), air_cache: Rnd::rnd(r), submarine_detection: Rnd::rnd(r), carrier_submarine_detection: Rnd::rnd(r), mission_owner: Rnd::rnd(r), targeted_spotting_known: Rnd::rnd(r), targeted_spotting: Rnd::rnd(r) } } }
impl Rnd for NavalMissionCommanderRow { fn rnd(r: &mut Random) -> Self { Self { country: Rnd::rnd(r), reference: Rnd::rnd(r), source: Rnd::rnd(r), coordination: Rnd::rnd(r), detection: Rnd::rnd(r), speed: Rnd::rnd(r), spotting: Rnd::rnd(r), night_spotting: Rnd::rnd(r), visibility: Rnd::rnd(r), raiding: Rnd::rnd(r), range: Rnd::rnd(r), range_factor: Rnd::rnd(r) } } }
impl Rnd for NavalMissionCountryRow { fn rnd(r: &mut Random) -> Self { Self { country: Rnd::rnd(r), coordination: Rnd::rnd(r), detection: Rnd::rnd(r), speed: Rnd::rnd(r), spotting: Rnd::rnd(r), night_spotting: Rnd::rnd(r), visibility: Rnd::rnd(r), raiding: Rnd::rnd(r), escort: Rnd::rnd(r), weather_reduction: Rnd::rnd(r), range: Rnd::rnd(r), range_factor: Rnd::rnd(r), underway: Rnd::rnd(r), hubs: Rnd::rnd(r), escort_tree: Rnd::rnd(r) } } }
impl Rnd for NavalMissionLedgerRow { fn rnd(r: &mut Random) -> Self { Self { owner: Rnd::rnd(r), region: Rnd::rnd(r), task_forces: Rnd::rnd(r), ring: Rnd::rnd(r), positive: Rnd::rnd(r), total: Rnd::rnd(r) } } }
impl Rnd for NavalMissionTaskForceRow { fn rnd(r: &mut Random) -> Self { Self { task_force: Rnd::rnd(r), mission_owner: Rnd::rnd(r), raiding_factor: Rnd::rnd(r), local_coordination: Rnd::rnd(r), local_raiding: Rnd::rnd(r), local_detection: Rnd::rnd(r), local_speed: Rnd::rnd(r), local_spotting: Rnd::rnd(r), local_night_spotting: Rnd::rnd(r), local_visibility: Rnd::rnd(r), weather_coordination: Rnd::rnd(r), weather_raiding: Rnd::rnd(r), weather_detection: Rnd::rnd(r), weather_speed: Rnd::rnd(r), weather_spotting: Rnd::rnd(r), weather_night_spotting: Rnd::rnd(r), weather_visibility: Rnd::rnd(r), leader: Rnd::rnd(r), headquarters: Rnd::rnd(r), range_fleet: Rnd::rnd(r), range_begin: Rnd::rnd(r), range_end: Rnd::rnd(r), convoys: Rnd::rnd(r), raiding_spotting: Rnd::rnd(r), raiding_region: Rnd::rnd(r), raiding_targets: Rnd::rnd(r), raiding_target_country: Rnd::rnd(r), raiding_target_convoys: Rnd::rnd(r), raiding_transport_invasion: Rnd::rnd(r), raiding_convoy_variant: Rnd::rnd(r), raiding_convoy_surface_detection: Rnd::rnd(r), raiding_convoy_sub_detection: Rnd::rnd(r), raiding_convoy_visibility: Rnd::rnd(r), raiding_convoy_maximum_speed: Rnd::rnd(r), raiding_source_speed: Rnd::rnd(r), raiding_source_terrain_class: Rnd::rnd(r), range_base: Rnd::rnd(r), fuel: Rnd::rnd(r), fuel_requested: Rnd::rnd(r), underway: Rnd::rnd(r), replenishment: Rnd::rnd(r), replenishment_limit: Rnd::rnd(r), local_range: Rnd::rnd(r), local_range_factor: Rnd::rnd(r), weather_range: Rnd::rnd(r), weather_range_factor: Rnd::rnd(r) } } }
impl Rnd for NavalRegionalMineRow { fn rnd(r: &mut Random) -> Self { Self { country: Rnd::rnd(r), kind: Rnd::rnd(r), region: Rnd::rnd(r), amount: Rnd::rnd(r) } } }
impl Rnd for NavalRepairChildRow { fn rnd(r: &mut Random) -> Self { Self { task_force: Rnd::rnd(r), ordinal: Rnd::rnd(r), child: Rnd::rnd(r) } } }
impl Rnd for NavalRefitProgressRow { fn rnd(r: &mut Random) -> Self { Self { line: Rnd::rnd(r), progress_raw: Rnd::rnd(r) } } }
impl Rnd for NavalRefitShipRow { fn rnd(r: &mut Random) -> Self { Self { ship: Rnd::rnd(r), line: Rnd::rnd(r) } } }
impl Rnd for NavalRepairQueueRow { fn rnd(r: &mut Random) -> Self { Self { province: Rnd::rnd(r), ordinal: Rnd::rnd(r), ship: Rnd::rnd(r) } } }
impl Rnd for NavalRepairBaseRow { fn rnd(r: &mut Random) -> Self { Self { province: Rnd::rnd(r), priority: Rnd::rnd(r), allocated_dockyards: Rnd::rnd(r) } } }
impl Rnd for NavalTaskForceCompositionRow { fn rnd(r: &mut Random) -> Self { Self { task_force: Rnd::rnd(r), kind: Rnd::rnd(r), ordinal: Rnd::rnd(r), sub_unit: Rnd::rnd(r), role: Rnd::rnd(r), definition: Rnd::rnd(r), amount: Rnd::rnd(r) } } }
impl Rnd for NavalRepairTaskForceRow { fn rnd(r: &mut Random) -> Self { Self { task_force: Rnd::rnd(r), repair_mode: Rnd::rnd(r), repair_split: Rnd::rnd(r), repair_target: Rnd::rnd(r), auto_reinforcement: Rnd::rnd(r), refit_variant: Rnd::rnd(r), refit_after_repair: Rnd::rnd(r), composition_token: Rnd::rnd(r), merge_after_repair: Rnd::rnd(r) } } }
impl Rnd for NavalRepairFleetRow { fn rnd(r: &mut Random) -> Self { Self { fleet: Rnd::rnd(r), automated_homebase: Rnd::rnd(r) } } }
impl Rnd for NavalRepairCountryRow { fn rnd(r: &mut Random) -> Self { Self { country: Rnd::rnd(r), max_factories_for_repair: Rnd::rnd(r), max_allowed_dockyards_to_repair: Rnd::rnd(r), num_used_dockyards: Rnd::rnd(r) } } }
impl Rnd for NavalAccidentReportRow { fn rnd(r: &mut Random) -> Self { Self { country: Rnd::rnd(r), ordinal: Rnd::rnd(r), kind: Rnd::rnd(r), mine_owner: Rnd::rnd(r), region: Rnd::rnd(r), equipment: Rnd::rnd(r), damage: Rnd::rnd(r), sunk: Rnd::rnd(r), ship: Rnd::rnd(r), owner: Rnd::rnd(r), expire_hour: Rnd::rnd(r) } } }
impl Rnd for NavalCombatParticipantRow { fn rnd(r: &mut Random) -> Self { Self { combat: Rnd::rnd(r), side: Rnd::rnd(r), battle_slot: Rnd::rnd(r), ship: Rnd::rnd(r), owner: Rnd::rnd(r), state: Rnd::rnd(r) } } }
impl Rnd for NavalCombatRow { fn rnd(r: &mut Random) -> Self { Self { id: Rnd::rnd(r), province: Rnd::rnd(r), attacker_positioning: Rnd::rnd(r), defender_positioning: Rnd::rnd(r), attacker_anti_air: Rnd::rnd(r), defender_anti_air: Rnd::rnd(r), registry_ordinal: Rnd::rnd(r) } } }
impl Rnd for ShipRow { fn rnd(r: &mut Random) -> Self { Self { name: Rnd::rnd(r), naming: Rnd::rnd(r), required_manpower: Rnd::rnd(r), id: Rnd::rnd(r), task_force: Rnd::rnd(r), strength: Rnd::rnd(r), organisation: Rnd::rnd(r), experience: Rnd::rnd(r), category: Rnd::rnd(r), sunk_convoys: Rnd::rnd(r), class_id: Rnd::rnd(r), acquired_manpower: Rnd::rnd(r) } } }
impl Rnd for ShipNamingOperands { fn rnd(r: &mut Random) -> Self { Self { kind: Rnd::rnd(r), order: Rnd::rnd(r), ordered: Rnd::rnd(r), override_name: Rnd::rnd(r), programmatic: Rnd::rnd(r), equipment: Rnd::rnd(r) } } }
impl Rnd for TaskForceRow { fn rnd(r: &mut Random) -> Self { Self { id: Rnd::rnd(r), fleet: Rnd::rnd(r), roster_owner: Rnd::rnd(r), logical_owner: Rnd::rnd(r), expeditionary_owner: Rnd::rnd(r), province: Rnd::rnd(r), mission: Rnd::rnd(r), route_count: Rnd::rnd(r), combat_references: Rnd::rnd(r) } } }
impl Rnd for FleetRow { fn rnd(r: &mut Random) -> Self { Self { id: Rnd::rnd(r), owner: Rnd::rnd(r), home_base: Rnd::rnd(r), name: Rnd::rnd(r), leader: Rnd::rnd(r) } } }
impl Rnd for DivisionPanelSourceRow { fn rnd(r: &mut Random) -> Self { Self { kind: Rnd::rnd(r), owner: Rnd::rnd(r), ordinal: Rnd::rnd(r), node: Rnd::rnd(r), reason: Rnd::rnd(r) } } }
impl Rnd for DivisionHistoryRow { fn rnd(r: &mut Random) -> Self { Self { division: Rnd::rnd(r), list: Rnd::rnd(r), ordinal: Rnd::rnd(r), available: Rnd::rnd(r), reason: Rnd::rnd(r), amount: Rnd::rnd(r), name: Rnd::rnd(r), custom_name: Rnd::rnd(r), kind: Rnd::rnd(r), target_country: Rnd::rnd(r), hour: Rnd::rnd(r), medal_token: Rnd::rnd(r), medal_definition: Rnd::rnd(r), medal_enabled: Rnd::rnd(r), medal_count: Rnd::rnd(r), inherit: Rnd::rnd(r), multiplier: Rnd::rnd(r), orders: Rnd::rnd(r), provinces: Rnd::rnd(r), sunk_ship: Rnd::rnd(r) } } }
impl Rnd for ArmyGroupMemberRow { fn rnd(r: &mut Random) -> Self { Self { group: Rnd::rnd(r), ordinal: Rnd::rnd(r), child: Rnd::rnd(r) } } }
impl Rnd for OrdersGroupMemberRow { fn rnd(r: &mut Random) -> Self { Self { group: Rnd::rnd(r), ordinal: Rnd::rnd(r), unit: Rnd::rnd(r) } } }
impl Rnd for OrdersGroupRow { fn rnd(r: &mut Random) -> Self { Self { handle: Rnd::rnd(r), country: Rnd::rnd(r), is_army_group: Rnd::rnd(r), motorization_level: Rnd::rnd(r), theatre: Rnd::rnd(r), theatre_ordinal: Rnd::rnd(r), theater_group: Rnd::rnd(r), parent: Rnd::rnd(r), leader: Rnd::rnd(r), hq_provider: Rnd::rnd(r), name: Rnd::rnd(r) } } }
impl Rnd for StationedUnitRow { fn rnd(r: &mut Random) -> Self { Self { theatre: Rnd::rnd(r), ordinal: Rnd::rnd(r), unit: Rnd::rnd(r) } } }
impl Rnd for TheatreAreaRow { fn rnd(r: &mut Random) -> Self { Self { theatre: Rnd::rnd(r), ordinal: Rnd::rnd(r), representative: Rnd::rnd(r), provinces: Rnd::rnd(r) } } }
impl Rnd for VolunteerHostRow { fn rnd(r: &mut Random) -> Self { Self { country: Rnd::rnd(r), position: Rnd::rnd(r), host: Rnd::rnd(r), deployed_divisions: Rnd::rnd(r), air_capacity_modifier: Rnd::rnd(r) } } }
impl Rnd for SentVolunteerRow { fn rnd(r: &mut Random) -> Self { Self { country: Rnd::rnd(r), ordinal: Rnd::rnd(r), division: Rnd::rnd(r) } } }
impl Rnd for InvasionPreparationRow { fn rnd(r: &mut Random) -> Self { Self { owner_group: Rnd::rnd(r), instance: Rnd::rnd(r), progress: Rnd::rnd(r), target: Rnd::rnd(r), country_term: Rnd::rnd(r), relation_term: Rnd::rnd(r), relation_bonus: Rnd::rnd(r), leader_term: Rnd::rnd(r), leader_applies: Rnd::rnd(r), days_term: Rnd::rnd(r), unit_owner: Rnd::rnd(r), zero_war_present: Rnd::rnd(r), zero_war_retired: Rnd::rnd(r), zero_co_belligerent: Rnd::rnd(r), co_belligerents: Rnd::rnd(r) } } }
impl Rnd for LandTheatreMemberRow { fn rnd(r: &mut Random) -> Self { Self { orders_group: Rnd::rnd(r), theater_group: Rnd::rnd(r), ordinal: Rnd::rnd(r) } } }
impl Rnd for LandTheatreGroupRow { fn rnd(r: &mut Random) -> Self { Self { id: Rnd::rnd(r), theatre: Rnd::rnd(r), ordinal: Rnd::rnd(r), priority: Rnd::rnd(r), name: Rnd::rnd(r) } } }
impl Rnd for LandTheatreRow { fn rnd(r: &mut Random) -> Self { Self { id: Rnd::rnd(r), owner: Rnd::rnd(r), ordinal: Rnd::rnd(r), volunteers_theatre: Rnd::rnd(r) } } }
impl Rnd for RailEdgeRow { fn rnd(r: &mut Random) -> Self { Self { from: Rnd::rnd(r), to: Rnd::rnd(r), level: Rnd::rnd(r) } } }
impl Rnd for RailCooldownRow { fn rnd(r: &mut Random) -> Self { Self { province: Rnd::rnd(r), cooldown_ticks: Rnd::rnd(r), building: Rnd::rnd(r), selection: Rnd::rnd(r), selection_hour: Rnd::rnd(r), building_bound: Rnd::rnd(r) } } }
impl Rnd for RailwaySelectionInputs { fn rnd(r: &mut Random) -> Self { Self { levels: Rnd::rnd(r), pair_count: Rnd::rnd(r), building_level: Rnd::rnd(r) } } }
impl Rnd for RailwayBuildingState { fn rnd(r: &mut Random) -> Self { Self { building: Rnd::rnd(r) } } }
impl Rnd for RailwayBuildingHealth { fn rnd(r: &mut Random) -> Self { Self { level: Rnd::rnd(r), healthy: Rnd::rnd(r), partial: Rnd::rnd(r) } } }
impl Rnd for ForeignHomebaseRow { fn rnd(r: &mut Random) -> Self { Self { country: Rnd::rnd(r), ordinal: Rnd::rnd(r), province: Rnd::rnd(r), supply: Rnd::rnd(r), start: Rnd::rnd(r), penalty: Rnd::rnd(r), added_penalty: Rnd::rnd(r), duration: Rnd::rnd(r), hours: Rnd::rnd(r), decay: Rnd::rnd(r), base: Rnd::rnd(r), source: Rnd::rnd(r) } } }
impl Rnd for DisruptedSupplyRow { fn rnd(r: &mut Random) -> Self { Self { country: Rnd::rnd(r), province: Rnd::rnd(r), node_type: Rnd::rnd(r), value: Rnd::rnd(r) } } }
impl Rnd for HubMotorizationRow { fn rnd(r: &mut Random) -> Self { Self { owner: Rnd::rnd(r), actor: Rnd::rnd(r), node_index: Rnd::rnd(r), map_entry_index: Rnd::rnd(r), province: Rnd::rnd(r), node_type: Rnd::rnd(r), level: Rnd::rnd(r) } } }
impl Rnd for ProvinceSupplyRow { fn rnd(r: &mut Random) -> Self { Self { province: Rnd::rnd(r), controller_index: Rnd::rnd(r), capital_country_index: Rnd::rnd(r), supply_node_level: Rnd::rnd(r), naval_base_level: Rnd::rnd(r), flags: Rnd::rnd(r) } } }
impl Rnd for CountryTacticUnlockRow { fn rnd(r: &mut Random) -> Self { Self { country: Rnd::rnd(r), unlocked_tactic_ids: Rnd::rnd(r) } } }
impl Rnd for PreferredTacticRow { fn rnd(r: &mut Random) -> Self { Self { country: Rnd::rnd(r), tactic_id: Rnd::rnd(r), token: Rnd::rnd(r) } } }
impl Rnd for LandCombatProgressRow { fn rnd(r: &mut Random) -> Self { Self { combat: Rnd::rnd(r), attacker_progress: Rnd::rnd(r), defender_progress: Rnd::rnd(r), direction_attacker: Rnd::rnd(r), direction_province: Rnd::rnd(r), attacker_manpower_loss: Rnd::rnd(r), defender_manpower_loss: Rnd::rnd(r), attacker_equipment_losses: Rnd::rnd(r), defender_equipment_losses: Rnd::rnd(r) } } }
impl Rnd for LandEquipmentLoss { fn rnd(r: &mut Random) -> Self { Self { variant: Rnd::rnd(r), amount_raw: Rnd::rnd(r) } } }
impl Rnd for CountryTemplateStateRow { fn rnd(r: &mut Random) -> Self { Self { garrison_priority: Rnd::rnd(r), country: Rnd::rnd(r), selected_staff: Rnd::rnd(r), next_hq_order: Rnd::rnd(r), lock_all: Rnd::rnd(r), garrisons: Rnd::rnd(r) } } }
impl Rnd for GarrisonTemplateSelection { fn rnd(r: &mut Random) -> Self { Self { occupied: Rnd::rnd(r), state: Rnd::rnd(r), template: Rnd::rnd(r) } } }
impl Rnd for DivisionRetreatBanRow { fn rnd(r: &mut Random) -> Self { Self { division: Rnd::rnd(r), owner: Rnd::rnd(r), bans: Rnd::rnd(r) } } }
impl Rnd for DivisionModelInputRow { fn rnd(r: &mut Random) -> Self { Self { division: Rnd::rnd(r), model_number: Rnd::rnd(r), camouflage: Rnd::rnd(r), exercising: Rnd::rnd(r) } } }
impl Rnd for DivisionCamouflage { fn rnd(r: &mut Random) -> Self { Self { category: Rnd::rnd(r) } } }
impl Rnd for DivisionStatusRow { fn rnd(r: &mut Random) -> Self { Self { division: Rnd::rnd(r), entrenchment: Rnd::rnd(r), entrenchment_cap: Rnd::rnd(r), supply_ratio: Rnd::rnd(r), attrition_value: Rnd::rnd(r), attrition_threshold: Rnd::rnd(r), exercising: Rnd::rnd(r), has_order: Rnd::rnd(r), invalid_orders: Rnd::rnd(r), strength_factor: Rnd::rnd(r), model_number: Rnd::rnd(r), acclimatization_maximum: Rnd::rnd(r), acclimatization: Rnd::rnd(r), move_flags: Rnd::rnd(r), border_combat_stats: Rnd::rnd(r), naming: Rnd::rnd(r), supply_grace_maximum: Rnd::rnd(r), supply_grace_remaining: Rnd::rnd(r), country_ordinal: Rnd::rnd(r), invalid_orders_reason: Rnd::rnd(r), supply: Rnd::rnd(r), dig_in_factor: Rnd::rnd(r), name: Rnd::rnd(r), attack: Rnd::rnd(r), camouflage: Rnd::rnd(r), attack_stats: Rnd::rnd(r), weather_factor: Rnd::rnd(r), name_template: Rnd::rnd(r), movement_stats: Rnd::rnd(r), out_of_supply_days: Rnd::rnd(r), commander_modifiers: Rnd::rnd(r), supply_ratio_exact: Rnd::rnd(r), supply_grace_exact: Rnd::rnd(r), experience: Rnd::rnd(r), pending_template: Rnd::rnd(r), officer_experience: Rnd::rnd(r), career_counter: Rnd::rnd(r), panel_source: Rnd::rnd(r), combat_movement: Rnd::rnd(r), organisation_exact: Rnd::rnd(r), maximum_organisation_exact: Rnd::rnd(r), commander_width_factor: Rnd::rnd(r) } } }
impl Rnd for DivisionMovementStats { fn rnd(r: &mut Random) -> Self { Self { terrain: Rnd::rnd(r), scalars: Rnd::rnd(r), fuel_rate: Rnd::rnd(r), air_defense: Rnd::rnd(r) } } }
impl Rnd for DivisionAttackStats { fn rnd(r: &mut Random) -> Self { Self { terrain: Rnd::rnd(r), river: Rnd::rnd(r), fort: Rnd::rnd(r), snow: Rnd::rnd(r), night: Rnd::rnd(r) } } }
impl Rnd for DivisionAttackInputs { fn rnd(r: &mut Random) -> Self { Self { sample_hour: Rnd::rnd(r), template: Rnd::rnd(r), stats: Rnd::rnd(r), terrain: Rnd::rnd(r), acclimatization: Rnd::rnd(r) } } }
impl Rnd for AttackStats { fn rnd(r: &mut Random) -> Self { Self { river: Rnd::rnd(r), fort: Rnd::rnd(r), snow: Rnd::rnd(r), night: Rnd::rnd(r) } } }
impl Rnd for DivisionSupplyFooter { fn rnd(r: &mut Random) -> Self { Self { asked: Rnd::rnd(r), received: Rnd::rnd(r), from_state: Rnd::rnd(r), air_drops: Rnd::rnd(r), disruption: Rnd::rnd(r), division_demand: Rnd::rnd(r), airplane_demand: Rnd::rnd(r), ship_demand: Rnd::rnd(r), origins: Rnd::rnd(r) } } }
impl Rnd for NameOperands { fn rnd(r: &mut Random) -> Self { Self { kind: Rnd::rnd(r), order: Rnd::rnd(r), ordered: Rnd::rnd(r), programmatic: Rnd::rnd(r), custom: Rnd::rnd(r), group: Rnd::rnd(r) } } }
impl Rnd for DivisionAcclimatization { fn rnd(r: &mut Random) -> Self { Self { category: Rnd::rnd(r), weight: Rnd::rnd(r) } } }
impl Rnd for DivisionPanelStatsRow { fn rnd(r: &mut Random) -> Self { Self { division: Rnd::rnd(r), panel_stats: Rnd::rnd(r), suppression: Rnd::rnd(r), status_maxima: Rnd::rnd(r) } } }
impl Rnd for DivisionMovementRow { fn rnd(r: &mut Random) -> Self { Self { division: Rnd::rnd(r), source: Rnd::rnd(r), target: Rnd::rnd(r), numerator: Rnd::rnd(r), retreat: Rnd::rnd(r), strategic_redeployment: Rnd::rnd(r), naval_transfer: Rnd::rnd(r), combat_count: Rnd::rnd(r), path_total: Rnd::rnd(r), path: Rnd::rnd(r), alternate_total: Rnd::rnd(r), alternate_path: Rnd::rnd(r), combat_role: Rnd::rnd(r), combat_province: Rnd::rnd(r), map_entity: Rnd::rnd(r), strategic_action: Rnd::rnd(r), withdrawal: Rnd::rnd(r), movement_priority: Rnd::rnd(r), order_transport: Rnd::rnd(r), combat_references: Rnd::rnd(r), fuel: Rnd::rnd(r), transport_speed: Rnd::rnd(r), own_base_speed: Rnd::rnd(r), queued_actions: Rnd::rnd(r) } } }
impl Rnd for DivisionOrderTransportInputs { fn rnd(r: &mut Random) -> Self { Self { naval_weight: Rnd::rnd(r), paradrop_eligible: Rnd::rnd(r), paradrop_modifiers: Rnd::rnd(r) } } }
impl Rnd for ParadropTransportModifiers { fn rnd(r: &mut Random) -> Self { Self { country_term: Rnd::rnd(r), commander_term: Rnd::rnd(r) } } }
impl Rnd for game_values::strategic_action::StrategicAction { fn rnd(r: &mut Random) -> Self { match r.next() % 3 { 0 => Self::Unreached, 1 => Self::Available(Rnd::rnd(r)), _ => Self::Withheld(Rnd::rnd(r)) } } }
impl Rnd for game_values::strategic_action::StrategicActionFailure { fn rnd(r: &mut Random) -> Self { match r.next() % 6 { 0 => Self::Owner, 1 => Self::CountryModifier, 2 => Self::CurrentState, 3 => Self::StateModifier, 4 => Self::Friendly, _ => Self::FriendlyStateModifier } } }
impl Rnd for game_values::strategic_action::StrategicRedeploymentInputs { fn rnd(r: &mut Random) -> Self { Self { country_modifier: Rnd::rnd(r), state_modifier: Rnd::rnd(r), friendly_state_modifier: Rnd::rnd(r) } } }
impl Rnd for DivisionEtaInputsRow { fn rnd(r: &mut Random) -> Self { Self { division: Rnd::rnd(r), sample_hour: Rnd::rnd(r), speed_modifier: Rnd::rnd(r), speed_base: Rnd::rnd(r), speed_org: Rnd::rnd(r), speed_fuel: Rnd::rnd(r), current_speed: Rnd::rnd(r), terrain_speed: Rnd::rnd(r), fort_penalty: Rnd::rnd(r), snow_penalty: Rnd::rnd(r), river_adjustment: Rnd::rnd(r), river_leader: Rnd::rnd(r), class: Rnd::rnd(r), rail_country_modifier: Rnd::rnd(r), rail_state_modifier: Rnd::rnd(r), rail_friendly_state_modifier: Rnd::rnd(r), leg_river_combined: Rnd::rnd(r), leg_transport_speed: Rnd::rnd(r), leg_rail_speed: Rnd::rnd(r) } } }
impl Rnd for TerrainSpeed { fn rnd(r: &mut Random) -> Self { Self { terrain: Rnd::rnd(r), modifier: Rnd::rnd(r) } } }
impl Rnd for FactionTheatreRow { fn rnd(r: &mut Random) -> Self { Self { faction: Rnd::rnd(r), ordinal: Rnd::rnd(r), icon: Rnd::rnd(r), regions: Rnd::rnd(r), country_count: Rnd::rnd(r), hidden_for: Rnd::rnd(r), name: Rnd::rnd(r), owner: Rnd::rnd(r), commander: Rnd::rnd(r), countries: Rnd::rnd(r) } } }
impl Rnd for FrontRow { fn rnd(r: &mut Random) -> Self { Self { front: Rnd::rnd(r), section_ids: Rnd::rnd(r), section_ends: Rnd::rnd(r), province_pairs: Rnd::rnd(r) } } }
impl Rnd for OrdersGroupPlanRow { fn rnd(r: &mut Random) -> Self { Self { group: Rnd::rnd(r), red: Rnd::rnd(r), green: Rnd::rnd(r), blue: Rnd::rnd(r), alpha: Rnd::rnd(r), primary_orders: Rnd::rnd(r), fallback_orders: Rnd::rnd(r), name: Rnd::rnd(r) } } }
impl Rnd for ArmyOrderPlanRow { fn rnd(r: &mut Random) -> Self { Self { owner_group: Rnd::rnd(r), instance: Rnd::rnd(r), front: Rnd::rnd(r), front_valid: Rnd::rnd(r), section: Rnd::rnd(r), segment_start: Rnd::rnd(r), segment_end: Rnd::rnd(r), blitz: Rnd::rnd(r), withdraw: Rnd::rnd(r), fallback: Rnd::rnd(r), virtual_order: Rnd::rnd(r), has_child: Rnd::rnd(r), owner_override: Rnd::rnd(r), assigned_divisions: Rnd::rnd(r), predecessors: Rnd::rnd(r), successors: Rnd::rnd(r), name_prefix: Rnd::rnd(r), name: Rnd::rnd(r), name_first: Rnd::rnd(r), name_second: Rnd::rnd(r), name_unique: Rnd::rnd(r), name_postfix: Rnd::rnd(r), child_fronts: Rnd::rnd(r), invasion_transports: Rnd::rnd(r), execution: Rnd::rnd(r) } } }
impl Rnd for OrderExecutionInputs { fn rnd(r: &mut Random) -> Self { Self { route_is_ok: Rnd::rnd(r), paradrop: Rnd::rnd(r) } } }
impl Rnd for ParadropPreparationInputs { fn rnd(r: &mut Random) -> Self { Self { progress: Rnd::rnd(r), terms: Rnd::rnd(r) } } }
impl Rnd for ParadropPreparationTerms { fn rnd(r: &mut Random) -> Self { Self { target: Rnd::rnd(r), country_term: Rnd::rnd(r), relation_term: Rnd::rnd(r), leader_term: Rnd::rnd(r), days_term: Rnd::rnd(r) } } }
impl Rnd for OrderChildFrontInputs { fn rnd(r: &mut Random) -> Self { Self { area_province_count: Rnd::rnd(r), count: Rnd::rnd(r), group_child_count: Rnd::rnd(r), sections: Rnd::rnd(r) } } }
impl Rnd for OrderChildFront { fn rnd(r: &mut Random) -> Self { Self { group: Rnd::rnd(r), segment_start: Rnd::rnd(r), segment_end: Rnd::rnd(r) } } }
impl Rnd for TrainInventoryRow { fn rnd(r: &mut Random) -> Self { Self { country: Rnd::rnd(r), node_count: Rnd::rnd(r), allocations: Rnd::rnd(r), controller_access: Rnd::rnd(r), allocated_trucks: Rnd::rnd(r), required_trucks_raw: Rnd::rnd(r), required_trains: Rnd::rnd(r) } } }
impl Rnd for TrainAllocation { fn rnd(r: &mut Random) -> Self { Self { variant: Rnd::rnd(r), count: Rnd::rnd(r) } } }
impl Rnd for SupplyNodeRow { fn rnd(r: &mut Random) -> Self { Self { country: Rnd::rnd(r), index: Rnd::rnd(r), province: Rnd::rnd(r), kind: Rnd::rnd(r), flag: Rnd::rnd(r), available: Rnd::rnd(r), consumed: Rnd::rnd(r), parent: Rnd::rnd(r), route_from: Rnd::rnd(r), route_to: Rnd::rnd(r), break_after: Rnd::rnd(r), path: Rnd::rnd(r) } } }
impl Rnd for DivisionCensusRow { fn rnd(r: &mut Random) -> Self { Self { country: Rnd::rnd(r), grouped: Rnd::rnd(r), ungrouped: Rnd::rnd(r) } } }
impl Rnd for LandEventCoverageRow { fn rnd(r: &mut Random) -> Self { Self { id: Rnd::rnd(r), epoch: Rnd::rnd(r), from_hour: Rnd::rnd(r), to_hour: Rnd::rnd(r), complete: Rnd::rnd(r), lost_events: Rnd::rnd(r) } } }
impl Rnd for LandDivisionDamageRow { fn rnd(r: &mut Random) -> Self { Self { id: Rnd::rnd(r), hour: Rnd::rnd(r), combat: Rnd::rnd(r), target: Rnd::rnd(r), attacker: Rnd::rnd(r), army: Rnd::rnd(r), strength_raw: Rnd::rnd(r) } } }
impl Rnd for LandCombatEdgesRow { fn rnd(r: &mut Random) -> Self { Self { id: Rnd::rnd(r), kind: Rnd::rnd(r), hour: Rnd::rnd(r), combat: Rnd::rnd(r), division: Rnd::rnd(r), side: Rnd::rnd(r), manpower: Rnd::rnd(r), casualties_before: Rnd::rnd(r), casualties_after: Rnd::rnd(r), withheld: Rnd::rnd(r), pending_strength_raw: Rnd::rnd(r) } } }
impl Rnd for DestroyedDivisionsRow { fn rnd(r: &mut Random) -> Self { Self { id: Rnd::rnd(r), division: Rnd::rnd(r), owner: Rnd::rnd(r), killer_country: Rnd::rnd(r), killer_division: Rnd::rnd(r), province: Rnd::rnd(r), destination: Rnd::rnd(r), combats: Rnd::rnd(r), hour: Rnd::rnd(r), triggering_combat: Rnd::rnd(r), combat_province: Rnd::rnd(r) } } }
impl Rnd for LandCombatResultsRow { fn rnd(r: &mut Random) -> Self { Self { id: Rnd::rnd(r), combat: Rnd::rnd(r), province: Rnd::rnd(r), day: Rnd::rnd(r), duration: Rnd::rnd(r), end_hour: Rnd::rnd(r), sides: Rnd::rnd(r), winners: Rnd::rnd(r), border_war: Rnd::rnd(r), border_end_flags: Rnd::rnd(r), border_terminating: Rnd::rnd(r), on_action_winners: Rnd::rnd(r), history_countries: Rnd::rnd(r), history_tags: Rnd::rnd(r), losses: Rnd::rnd(r), observers: Rnd::rnd(r) } } }
impl Rnd for LandTerminalObserver { fn rnd(r: &mut Random) -> Self { Self { attacker: Rnd::rnd(r), kind: Rnd::rnd(r), item: Rnd::rnd(r), values: Rnd::rnd(r) } } }
impl Rnd for LandSideLosses { fn rnd(r: &mut Random) -> Self { Self { manpower: Rnd::rnd(r), equipment: Rnd::rnd(r) } } }
impl Rnd for LandResultSide { fn rnd(r: &mut Random) -> Self { Self { countries: Rnd::rnd(r), secondary_countries: Rnd::rnd(r), commander: Rnd::rnd(r), outcome_flags: Rnd::rnd(r), progress: Rnd::rnd(r) } } }
impl Rnd for DivisionLandInputsRow { fn rnd(r: &mut Random) -> Self { Self { division: Rnd::rnd(r), manpower: Rnd::rnd(r), received_supply: Rnd::rnd(r), maximum_grace: Rnd::rnd(r), remaining_grace: Rnd::rnd(r), naval_transfer: Rnd::rnd(r) } } }
impl Rnd for DivisionManpowerContributor { fn rnd(r: &mut Random) -> Self { Self { country: Rnd::rnd(r), amount: Rnd::rnd(r) } } }
impl Rnd for NavalCombatResultDetailsRow { fn rnd(r: &mut Random) -> Self { Self { result: Rnd::rnd(r), sides: Rnd::rnd(r) } } }
impl Rnd for NavalResultSideDetails { fn rnd(r: &mut Random) -> Self { Self { leader: Rnd::rnd(r), hq_leader: Rnd::rnd(r), hq_influences: Rnd::rnd(r), ships: Rnd::rnd(r), planes: Rnd::rnd(r), hq_modifiers: Rnd::rnd(r), commander_context: Rnd::rnd(r), hq_commander_context: Rnd::rnd(r) } } }
impl Rnd for NavalCommanderInputs { fn rnd(r: &mut Random) -> Self { Self { commander: Rnd::rnd(r), country: Rnd::rnd(r), category: Rnd::rnd(r), experience: Rnd::rnd(r), skills: Rnd::rnd(r), skill_definitions: Rnd::rnd(r), next_skill: Rnd::rnd(r), name: Rnd::rnd(r), description: Rnd::rnd(r), presentation: Rnd::rnd(r), traits: Rnd::rnd(r), learning_traits: Rnd::rnd(r), learning_threshold: Rnd::rnd(r), modifiers: Rnd::rnd(r), modifier_feature_flags: Rnd::rnd(r), modifier_callback_kind: Rnd::rnd(r), tooltips: Rnd::rnd(r), timed_traits: Rnd::rnd(r) } } }
impl Rnd for LandCombatCommanderTimedTrait { fn rnd(r: &mut Random) -> Self { Self { token_id: Rnd::rnd(r), definition_ordinal: Rnd::rnd(r), remaining_days: Rnd::rnd(r) } } }
impl Rnd for LandCombatCommanderPortraitTooltip { fn rnd(r: &mut Random) -> Self { Self { source: Rnd::rnd(r), bucket: Rnd::rnd(r), key: Rnd::rnd(r), text: Rnd::rnd(r) } } }
impl Rnd for LandCombatCommanderPortraitModifier { fn rnd(r: &mut Random) -> Self { Self { source: Rnd::rnd(r), id: Rnd::rnd(r), value: Rnd::rnd(r), metadata_flags: Rnd::rnd(r), category_mask: Rnd::rnd(r), feature_selector: Rnd::rnd(r) } } }
impl Rnd for LandCombatCommanderLearningTrait { fn rnd(r: &mut Random) -> Self { Self { token_id: Rnd::rnd(r), definition_ordinal: Rnd::rnd(r), required_experience: Rnd::rnd(r), experience: Rnd::rnd(r), token: Rnd::rnd(r) } } }
impl Rnd for LandCombatCommanderTrait { fn rnd(r: &mut Random) -> Self { Self { token_id: Rnd::rnd(r), definition_ordinal: Rnd::rnd(r), kind: Rnd::rnd(r), relevant: Rnd::rnd(r), token: Rnd::rnd(r) } } }
impl Rnd for CombatCommanderPresentation { fn rnd(r: &mut Random) -> Self { Self { character: Rnd::rnd(r), character_state: Rnd::rnd(r), character_country: Rnd::rnd(r), character_gender: Rnd::rnd(r), character_role_leader: Rnd::rnd(r), character_fallback_leader: Rnd::rnd(r), character_role_source: Rnd::rnd(r), fallback_text: Rnd::rnd(r), portraits: Rnd::rnd(r), role_traits: Rnd::rnd(r) } } }
impl Rnd for CombatCommanderPortraitEntry { fn rnd(r: &mut Random) -> Self { Self { role: Rnd::rnd(r), size: Rnd::rnd(r), is_set: Rnd::rnd(r), kind: Rnd::rnd(r), text: Rnd::rnd(r) } } }
impl Rnd for CombatCommanderSkillDefinition { fn rnd(r: &mut Random) -> Self { Self { present: Rnd::rnd(r), valid: Rnd::rnd(r), level: Rnd::rnd(r), required_experience: Rnd::rnd(r), category: Rnd::rnd(r) } } }
impl Rnd for NavalShipModifierSource { fn rnd(r: &mut Random) -> Self { Self { scope: Rnd::rnd(r), index: Rnd::rnd(r), selector: Rnd::rnd(r), reference: Rnd::rnd(r), weights: Rnd::rnd(r), movement: Rnd::rnd(r), dynamic_keys: Rnd::rnd(r), terms: Rnd::rnd(r) } } }
impl Rnd for NavalShipModifierTerm { fn rnd(r: &mut Random) -> Self { Self { key: Rnd::rnd(r), raw: Rnd::rnd(r), metadata_flags: Rnd::rnd(r), feature_selector: Rnd::rnd(r) } } }
impl Rnd for NavalResultPlane { fn rnd(r: &mut Random) -> Self { Self { variant: Rnd::rnd(r), variant_summary_inputs: Rnd::rnd(r), initial_planes: Rnd::rnd(r), current_planes: Rnd::rnd(r), lost_planes: Rnd::rnd(r), country: Rnd::rnd(r), name: Rnd::rnd(r), naval_hits: Rnd::rnd(r), air_hits: Rnd::rnd(r) } } }
impl Rnd for NavalCombatAirHit { fn rnd(r: &mut Random) -> Self { Self { variant: Rnd::rnd(r), count: Rnd::rnd(r), country: Rnd::rnd(r) } } }
impl Rnd for NavalCombatHit { fn rnd(r: &mut Random) -> Self { Self { target_slot: Rnd::rnd(r), target_name: Rnd::rnd(r), convoy: Rnd::rnd(r), damage: Rnd::rnd(r), denominator: Rnd::rnd(r), last_hit: Rnd::rnd(r) } } }
impl Rnd for NavalResultShip { fn rnd(r: &mut Random) -> Self { Self { member: Rnd::rnd(r), owner: Rnd::rnd(r), subunit_index: Rnd::rnd(r), formation_type: Rnd::rnd(r), build_cost_ic: Rnd::rnd(r), strength_ratio: Rnd::rnd(r), pride: Rnd::rnd(r), is_convoy: Rnd::rnd(r), name: Rnd::rnd(r), type_name: Rnd::rnd(r), sprite: Rnd::rnd(r), sunk_by: Rnd::rnd(r), variant: Rnd::rnd(r), convoy_client: Rnd::rnd(r), convoy_index: Rnd::rnd(r), naval_hits: Rnd::rnd(r), air_hits: Rnd::rnd(r) } } }
impl Rnd for NavalCombatShipRow { fn rnd(r: &mut Random) -> Self { Self { combat: Rnd::rnd(r), side: Rnd::rnd(r), battle_slot: Rnd::rnd(r), ship: Rnd::rnd(r), owner: Rnd::rnd(r), state: Rnd::rnd(r), member_source: Rnd::rnd(r), group_index: Rnd::rnd(r), member_index: Rnd::rnd(r), convoy: Rnd::rnd(r), subunit_index: Rnd::rnd(r), formation_type: Rnd::rnd(r), build_cost_ic: Rnd::rnd(r), cached_strength_ratio: Rnd::rnd(r), pride: Rnd::rnd(r), is_convoy: Rnd::rnd(r), name: Rnd::rnd(r), type_name: Rnd::rnd(r), sprite: Rnd::rnd(r), sunk_by: Rnd::rnd(r), variant: Rnd::rnd(r), arrival_hours: Rnd::rnd(r), received_criticals: Rnd::rnd(r), evacuation_state: Rnd::rnd(r), detection_state: Rnd::rnd(r), escape_progress: Rnd::rnd(r), escape_speed_base: Rnd::rnd(r), last_target: Rnd::rnd(r), received_damage: Rnd::rnd(r), live_ship: Rnd::rnd(r), live_convoy: Rnd::rnd(r), strength: Rnd::rnd(r), organisation: Rnd::rnd(r), base_organisation: Rnd::rnd(r), maximum_hit_points: Rnd::rnd(r), formation_flags: Rnd::rnd(r), weapon_context: Rnd::rnd(r), damage_entries: Rnd::rnd(r), air_hits: Rnd::rnd(r), naval_hits: Rnd::rnd(r) } } }
impl Rnd for NavalCombatDamage { fn rnd(r: &mut Random) -> Self { Self { source: Rnd::rnd(r), country: Rnd::rnd(r), damage: Rnd::rnd(r) } } }
impl Rnd for NavalShipWeaponContext { fn rnd(r: &mut Random) -> Self { Self { task_force: Rnd::rnd(r), country: Rnd::rnd(r), commander: Rnd::rnd(r), ship_class: Rnd::rnd(r), subunit: Rnd::rnd(r), weapon_bases: Rnd::rnd(r), weather_factor: Rnd::rnd(r), fuel: Rnd::rnd(r), night: Rnd::rnd(r), formation_flags: Rnd::rnd(r), detection_base: Rnd::rnd(r), air_base: Rnd::rnd(r), air_base_maximum: Rnd::rnd(r), air_detection_base: Rnd::rnd(r), terrain_name: Rnd::rnd(r), sources: Rnd::rnd(r) } } }
impl Rnd for NavalCombatLastTarget { fn rnd(r: &mut Random) -> Self { Self { present: Rnd::rnd(r), is_convoy: Rnd::rnd(r), target_group_member_count: Rnd::rnd(r) } } }
impl Rnd for NavalCombatAirBaseWingHandlesRow { fn rnd(r: &mut Random) -> Self { Self { base: Rnd::rnd(r), wings: Rnd::rnd(r) } } }
impl Rnd for NavalCombatDetailsRow { fn rnd(r: &mut Random) -> Self { Self { combat: Rnd::rnd(r), province: Rnd::rnd(r), day: Rnd::rnd(r), duration: Rnd::rnd(r), progress: Rnd::rnd(r), sides: Rnd::rnd(r), custom_sea: Rnd::rnd(r), custom_sea_error: Rnd::rnd(r) } } }
impl Rnd for NavalCombatSideDetails { fn rnd(r: &mut Random) -> Self { Self { damage_history: Rnd::rnd(r), original_health: Rnd::rnd(r), total_damage: Rnd::rnd(r), damage_by_type: Rnd::rnd(r), commander: Rnd::rnd(r), engaged: Rnd::rnd(r), retreating: Rnd::rnd(r), capital_screening: Rnd::rnd(r), carrier_screening: Rnd::rnd(r), positioning: Rnd::rnd(r), anti_air: Rnd::rnd(r), planes: Rnd::rnd(r), summary: Rnd::rnd(r), commander_inputs: Rnd::rnd(r), units: Rnd::rnd(r) } } }
impl Rnd for NavalCombatSummaryInputs { fn rnd(r: &mut Random) -> Self { Self { recent_join_penalty: Rnd::rnd(r), escort_bonus: Rnd::rnd(r), countries: Rnd::rnd(r), secondary_countries: Rnd::rnd(r), modifiers: Rnd::rnd(r), modifier_metadata: Rnd::rnd(r), feature_flags: Rnd::rnd(r), eligibility_callback: Rnd::rnd(r) } } }
impl Rnd for NavalCombatSummaryModifier { fn rnd(r: &mut Random) -> Self { Self { raw: Rnd::rnd(r), present: Rnd::rnd(r) } } }
impl Rnd for NavalCombatPlane { fn rnd(r: &mut Random) -> Self { Self { wing_types: Rnd::rnd(r), source: Rnd::rnd(r), group_index: Rnd::rnd(r), index: Rnd::rnd(r), carrier_slot: Rnd::rnd(r), carrier_member_present: Rnd::rnd(r), carrier_state: Rnd::rnd(r), air_base: Rnd::rnd(r), wings: Rnd::rnd(r), initial_planes: Rnd::rnd(r), current_planes: Rnd::rnd(r), casualties: Rnd::rnd(r), time_duration: Rnd::rnd(r), country: Rnd::rnd(r), date: Rnd::rnd(r), flags: Rnd::rnd(r), variant: Rnd::rnd(r), naval_hits: Rnd::rnd(r), air_hits: Rnd::rnd(r), kills: Rnd::rnd(r), efficiency: Rnd::rnd(r) } } }
impl Rnd for NavalCombatAirEfficiency { fn rnd(r: &mut Random) -> Self { Self { source: Rnd::rnd(r), pool_type_flags: Rnd::rnd(r), mission: Rnd::rnd(r), container_present: Rnd::rnd(r), base_crowding: Rnd::rnd(r), night: Rnd::rnd(r), modifiers: Rnd::rnd(r), modifier_metadata: Rnd::rnd(r), feature_flags: Rnd::rnd(r), eligibility_callback: Rnd::rnd(r) } } }
impl Rnd for NavalCombatAirEfficiencyModifier { fn rnd(r: &mut Random) -> Self { Self { raw: Rnd::rnd(r), present: Rnd::rnd(r) } } }
impl Rnd for NavalCombatAirWingKill { fn rnd(r: &mut Random) -> Self { Self { wing: Rnd::rnd(r), index: Rnd::rnd(r), category: Rnd::rnd(r), count: Rnd::rnd(r) } } }
impl Rnd for NavalDamageSource { fn rnd(r: &mut Random) -> Self { Self { token: Rnd::rnd(r), damage: Rnd::rnd(r) } } }
impl Rnd for CombatEngagementRefreshRow { fn rnd(r: &mut Random) -> Self { Self { kind: Rnd::rnd(r), target: Rnd::rnd(r), side: Rnd::rnd(r), viewer: Rnd::rnd(r), triggers: Rnd::rnd(r) } } }
impl Rnd for LandCombatSideRow { fn rnd(r: &mut Random) -> Self { Self { combat: Rnd::rnd(r), indicator: Rnd::rnd(r), flags: Rnd::rnd(r), attacker_primary: Rnd::rnd(r), attacker_secondary: Rnd::rnd(r), defender_primary: Rnd::rnd(r), defender_secondary: Rnd::rnd(r) } } }
impl Rnd for LandCombatDivisionModifierRow { fn rnd(r: &mut Random) -> Self { Self { combat: Rnd::rnd(r), side: Rnd::rnd(r), ordinal: Rnd::rnd(r), entries: Rnd::rnd(r), division: Rnd::rnd(r) } } }
impl Rnd for CombatModifierValue { fn rnd(r: &mut Random) -> Self { Self { id: Rnd::rnd(r), value_a: Rnd::rnd(r), value_b: Rnd::rnd(r) } } }
impl Rnd for LandCombatModifierRow { fn rnd(r: &mut Random) -> Self { Self { combat: Rnd::rnd(r), side: Rnd::rnd(r), border_values: Rnd::rnd(r), divisions: Rnd::rnd(r) } } }
impl Rnd for LandCombatDivisionRow { fn rnd(r: &mut Random) -> Self { Self { combat: Rnd::rnd(r), side: Rnd::rnd(r), ordinal: Rnd::rnd(r), role: Rnd::rnd(r), province: Rnd::rnd(r), division: Rnd::rnd(r), commander: Rnd::rnd(r), scales: Rnd::rnd(r), context: Rnd::rnd(r), width_terms: Rnd::rnd(r), direction_group: Rnd::rnd(r), exile: Rnd::rnd(r), categories: Rnd::rnd(r), reinforcement_speed: Rnd::rnd(r), own: Rnd::rnd(r) } } }
impl Rnd for LandCombatMemberValues { fn rnd(r: &mut Random) -> Self { Self { naming: Rnd::rnd(r), strength_combat_factor: Rnd::rnd(r), fuel_inputs: Rnd::rnd(r), stat_values: Rnd::rnd(r), armour: Rnd::rnd(r), piercing: Rnd::rnd(r), air_attack: Rnd::rnd(r), reconnaissance: Rnd::rnd(r), initiative: Rnd::rnd(r), base_speed: Rnd::rnd(r) } } }
impl Rnd for LandCombatExileInputs { fn rnd(r: &mut Random) -> Self { Self { origin_type: Rnd::rnd(r), country: Rnd::rnd(r), country_fallback: Rnd::rnd(r), location_cores: Rnd::rnd(r), occupiers: Rnd::rnd(r) } } }
impl Rnd for LandDivisionWidthTerm { fn rnd(r: &mut Random) -> Self { Self { subunit: Rnd::rnd(r), count: Rnd::rnd(r), width: Rnd::rnd(r) } } }
impl Rnd for LandDivisionContext { fn rnd(r: &mut Random) -> Self { Self { template: Rnd::rnd(r), leader_modifier_kind: Rnd::rnd(r), country_modifiers: Rnd::rnd(r), leader_modifiers: Rnd::rnd(r), modifier_metadata: Rnd::rnd(r), feature_flags: Rnd::rnd(r), eligibility_callback: Rnd::rnd(r) } } }
impl Rnd for LandDivisionModifier { fn rnd(r: &mut Random) -> Self { Self { raw: Rnd::rnd(r), present: Rnd::rnd(r) } } }
impl Rnd for LandCombatDetailsRow { fn rnd(r: &mut Random) -> Self { Self { combat: Rnd::rnd(r), province: Rnd::rnd(r), phase: Rnd::rnd(r), width_factor: Rnd::rnd(r), attacker_bonus: Rnd::rnd(r), defender_bonus: Rnd::rnd(r), stored_terrain_valid: Rnd::rnd(r), stored_terrain_name: Rnd::rnd(r), sides: Rnd::rnd(r), tactic_inputs: Rnd::rnd(r), border_war: Rnd::rnd(r), side_inputs: Rnd::rnd(r) } } }
impl Rnd for LandCombatSideInputs { fn rnd(r: &mut Random) -> Self { Self { anti_air_attack: Rnd::rnd(r), prevented_damage: Rnd::rnd(r), skill_progress: Rnd::rnd(r), skill_modifiers: Rnd::rnd(r), description_token: Rnd::rnd(r), timed_traits: Rnd::rnd(r), learning_traits: Rnd::rnd(r) } } }
impl Rnd for LandCombatLearningProgress { fn rnd(r: &mut Random) -> Self { Self { token_id: Rnd::rnd(r), definition_ordinal: Rnd::rnd(r), progress: Rnd::rnd(r), token: Rnd::rnd(r) } } }
impl Rnd for LandBorderWarInputs { fn rnd(r: &mut Random) -> Self { Self { transfer_state: Rnd::rnd(r), sides: Rnd::rnd(r), combat_width: Rnd::rnd(r) } } }
impl Rnd for LandBorderWarSide { fn rnd(r: &mut Random) -> Self { Self { country: Rnd::rnd(r), state: Rnd::rnd(r), win_event: Rnd::rnd(r), lose_event: Rnd::rnd(r) } } }
impl Rnd for LandCombatTacticInputs { fn rnd(r: &mut Random) -> Self { Self { preferred_tactic_ids: Rnd::rnd(r), country_weights: Rnd::rnd(r), country_weight_present: Rnd::rnd(r) } } }
impl Rnd for LandCombatTacticCountryWeight { fn rnd(r: &mut Random) -> Self { Self { country: Rnd::rnd(r), tactic_id: Rnd::rnd(r), modifier_key: Rnd::rnd(r), metadata_flags: Rnd::rnd(r), metadata_gate: Rnd::rnd(r), country_factor_raw: Rnd::rnd(r), accumulator_raw: Rnd::rnd(r), accumulator_entry_present: Rnd::rnd(r) } } }
impl Rnd for LandCombatSideDetails { fn rnd(r: &mut Random) -> Self { Self { committed: Rnd::rnd(r), reserves: Rnd::rnd(r), tactic_id: Rnd::rnd(r), tactic_kind: Rnd::rnd(r), tactic_counter_id: Rnd::rnd(r), tactic_token: Rnd::rnd(r), air_counts: Rnd::rnd(r), anti_air_attack: Rnd::rnd(r), air_kills: Rnd::rnd(r), damage: Rnd::rnd(r), ground_damage: Rnd::rnd(r), prevented_damage: Rnd::rnd(r), organisation_loss_sum: Rnd::rnd(r), organisation_loss_count: Rnd::rnd(r), commander: Rnd::rnd(r), commander_skill: Rnd::rnd(r), commander_category: Rnd::rnd(r), commander_country: Rnd::rnd(r), commander_experience: Rnd::rnd(r), commander_name_token: Rnd::rnd(r), commander_description_token: Rnd::rnd(r), commander_formation: Rnd::rnd(r), presentation: Rnd::rnd(r), traits: Rnd::rnd(r), timed_traits: Rnd::rnd(r), learning_traits: Rnd::rnd(r) } } }
impl Rnd for ArmyOrderRow { fn rnd(r: &mut Random) -> Self { Self { owner_group: Rnd::rnd(r), instance: Rnd::rnd(r), country: Rnd::rnd(r), order_type: Rnd::rnd(r), active: Rnd::rnd(r), path: Rnd::rnd(r), target_states: Rnd::rnd(r), paradrop_target: Rnd::rnd(r) } } }
impl Rnd for LandCombatRow { fn rnd(r: &mut Random) -> Self { Self { id: Rnd::rnd(r), province: Rnd::rnd(r), duration: Rnd::rnd(r), day: Rnd::rnd(r), attackers: Rnd::rnd(r), defenders: Rnd::rnd(r), attacker_classes: Rnd::rnd(r), defender_classes: Rnd::rnd(r) } } }
impl Rnd for DivisionRow { fn rnd(r: &mut Random) -> Self { Self { id: Rnd::rnd(r), roster_owner: Rnd::rnd(r), logical_owner: Rnd::rnd(r), expeditionary_owner: Rnd::rnd(r), province: Rnd::rnd(r), template: Rnd::rnd(r), hit_points: Rnd::rnd(r), organisation: Rnd::rnd(r), orders_group: Rnd::rnd(r), reveal_skip: Rnd::rnd(r), theatre: Rnd::rnd(r) } } }
impl Rnd for IntelNetworkAuxiliaryRow { fn rnd(r: &mut Random) -> Self { Self { owner: Rnd::rnd(r), target: Rnd::rnd(r), id: Rnd::rnd(r), kind: Rnd::rnd(r), subnetwork: Rnd::rnd(r), ordinal: Rnd::rnd(r), country: Rnd::rnd(r), count_a: Rnd::rnd(r), count_b: Rnd::rnd(r), count_c: Rnd::rnd(r), first: Rnd::rnd(r), second: Rnd::rnd(r), third: Rnd::rnd(r) } } }
impl Rnd for IntelSourceRow { fn rnd(r: &mut Random) -> Self { Self { owner: Rnd::rnd(r), pool: Rnd::rnd(r), source: Rnd::rnd(r), ordinal: Rnd::rnd(r), target: Rnd::rnd(r), civilian: Rnd::rnd(r), army: Rnd::rnd(r), navy: Rnd::rnd(r), air: Rnd::rnd(r), id: Rnd::rnd(r), removed: Rnd::rnd(r), next_id: Rnd::rnd(r), discriminant: Rnd::rnd(r), count: Rnd::rnd(r), other_count: Rnd::rnd(r), reference_country: Rnd::rnd(r), reference_pool: Rnd::rnd(r) } } }
impl Rnd for IntelContributionRow { fn rnd(r: &mut Random) -> Self { Self { owner: Rnd::rnd(r), kind: Rnd::rnd(r), pool: Rnd::rnd(r), ordinal: Rnd::rnd(r), target: Rnd::rnd(r), civilian: Rnd::rnd(r), army: Rnd::rnd(r), navy: Rnd::rnd(r), air: Rnd::rnd(r) } } }
impl Rnd for AgencyOperationBuffersRow { fn rnd(r: &mut Random) -> Self { Self { snapshot: Rnd::rnd(r), completed: Rnd::rnd(r), running: Rnd::rnd(r), ready: Rnd::rnd(r), unready: Rnd::rnd(r), offers: Rnd::rnd(r) } } }
impl Rnd for AgencyBufferedOffer { fn rnd(r: &mut Random) -> Self { Self { definition: Rnd::rnd(r), country: Rnd::rnd(r), state: Rnd::rnd(r), duration: Rnd::rnd(r) } } }
impl Rnd for AgencyBufferedOperation { fn rnd(r: &mut Random) -> Self { Self { operation: Rnd::rnd(r), state: Rnd::rnd(r) } } }
impl Rnd for AvailableAdvisorRow { fn rnd(r: &mut Random) -> Self { Self { country: Rnd::rnd(r), ordinal: Rnd::rnd(r), character: Rnd::rnd(r), idea: Rnd::rnd(r) } } }
impl Rnd for CountryIntelRow { fn rnd(r: &mut Random) -> Self { Self { owner_country: Rnd::rnd(r), target_index: Rnd::rnd(r), army: Rnd::rnd(r), air: Rnd::rnd(r), civilian: Rnd::rnd(r), navy: Rnd::rnd(r) } } }
impl Rnd for ScientistSkillRow { fn rnd(r: &mut Random) -> Self { Self { character: Rnd::rnd(r), ordinal: Rnd::rnd(r), token: Rnd::rnd(r), level: Rnd::rnd(r), experience_raw: Rnd::rnd(r) } } }
impl Rnd for CapturedOperativeReferenceRow { fn rnd(r: &mut Random) -> Self { Self { country: Rnd::rnd(r), ordinal: Rnd::rnd(r), operative: Rnd::rnd(r), owner: Rnd::rnd(r) } } }
impl Rnd for ScientistDailyRow { fn rnd(r: &mut Random) -> Self { Self { character: Rnd::rnd(r), country: Rnd::rnd(r), injury_days: Rnd::rnd(r), template_visibility: Rnd::rnd(r), template_origin: Rnd::rnd(r) } } }
impl Rnd for ScientistTemplateOrigin { fn rnd(r: &mut Random) -> Self { Self { file: Rnd::rnd(r), line: Rnd::rnd(r) } } }
impl Rnd for ScientistRow { fn rnd(r: &mut Random) -> Self { Self { character: Rnd::rnd(r), country: Rnd::rnd(r), ordinal: Rnd::rnd(r), trait_count: Rnd::rnd(r), skill_count: Rnd::rnd(r), active: Rnd::rnd(r) } } }
impl Rnd for UnitIntelRow { fn rnd(r: &mut Random) -> Self { Self { unit: Rnd::rnd(r), ordinal: Rnd::rnd(r), viewer: Rnd::rnd(r), level: Rnd::rnd(r) } } }
impl Rnd for HiredAdvisorRow { fn rnd(r: &mut Random) -> Self { Self { country: Rnd::rnd(r), ordinal: Rnd::rnd(r), character: Rnd::rnd(r), idea: Rnd::rnd(r), slot: Rnd::rnd(r) } } }
impl Rnd for OperationTokensRow { fn rnd(r: &mut Random) -> Self { Self { owner: Rnd::rnd(r), target: Rnd::rnd(r), tokens: Rnd::rnd(r) } } }
impl Rnd for FactionAdvisorRow { fn rnd(r: &mut Random) -> Self { Self { faction: Rnd::rnd(r), ordinal: Rnd::rnd(r), token: Rnd::rnd(r) } } }
impl Rnd for AdvisorTokenRow { fn rnd(r: &mut Random) -> Self { Self { ordinal: Rnd::rnd(r), token: Rnd::rnd(r) } } }
impl Rnd for CountryCharacterRow { fn rnd(r: &mut Random) -> Self { Self { country: Rnd::rnd(r), ordinal: Rnd::rnd(r), character: Rnd::rnd(r) } } }
impl Rnd for CharacterOperativeRow { fn rnd(r: &mut Random) -> Self { Self { character: Rnd::rnd(r), reference: Rnd::rnd(r), resolved: Rnd::rnd(r), category: Rnd::rnd(r), owner: Rnd::rnd(r), skill_level: Rnd::rnd(r), trait_definitions: Rnd::rnd(r), codename: Rnd::rnd(r), name: Rnd::rnd(r) } } }
impl Rnd for CharacterRoleTraitRow { fn rnd(r: &mut Random) -> Self { Self { character: Rnd::rnd(r), kind: Rnd::rnd(r), role: Rnd::rnd(r), tokens: Rnd::rnd(r), definitions: Rnd::rnd(r) } } }
impl Rnd for OperationAssignmentRow { fn rnd(r: &mut Random) -> Self { Self { operation: Rnd::rnd(r), ordinal: Rnd::rnd(r), operative: Rnd::rnd(r), selection: Rnd::rnd(r) } } }
impl Rnd for OperationCompletionRow { fn rnd(r: &mut Random) -> Self { Self { owner: Rnd::rnd(r), sequence: Rnd::rnd(r), id: Rnd::rnd(r), target: Rnd::rnd(r), definition_token: Rnd::rnd(r), completion_hour: Rnd::rnd(r), terminal: Rnd::rnd(r), bonus: Rnd::rnd(r), detected: Rnd::rnd(r), effect_description: Rnd::rnd(r), description_error: Rnd::rnd(r), description_required: Rnd::rnd(r) } } }
impl Rnd for OperationRow { fn rnd(r: &mut Random) -> Self { Self { id: Rnd::rnd(r), owner: Rnd::rnd(r), target: Rnd::rnd(r), target_province: Rnd::rnd(r), definition_token: Rnd::rnd(r), preparation_current: Rnd::rnd(r), preparation_required: Rnd::rnd(r), flag_40: Rnd::rnd(r), auto_repeat: Rnd::rnd(r), terminal: Rnd::rnd(r), start_hour: Rnd::rnd(r), duration_days: Rnd::rnd(r), phase_count: Rnd::rnd(r), assigned_slots: Rnd::rnd(r), bonus: Rnd::rnd(r), detected: Rnd::rnd(r), effect_description: Rnd::rnd(r), phases: Rnd::rnd(r), requirements: Rnd::rnd(r), equipment: Rnd::rnd(r), equipment_totals: Rnd::rnd(r), equipment_allow_zero: Rnd::rnd(r) } } }
impl Rnd for OperationEquipmentTotal { fn rnd(r: &mut Random) -> Self { Self { archetype: Rnd::rnd(r), amount: Rnd::rnd(r) } } }
impl Rnd for OperationEquipment { fn rnd(r: &mut Random) -> Self { Self { variant: Rnd::rnd(r), archetype: Rnd::rnd(r), amount: Rnd::rnd(r) } } }
impl Rnd for OperationRequirement { fn rnd(r: &mut Random) -> Self { Self { amount: Rnd::rnd(r), days: Rnd::rnd(r), archetype: Rnd::rnd(r), equipment: Rnd::rnd(r), uses_time: Rnd::rnd(r) } } }
impl Rnd for IntelNetworkSummaryRow { fn rnd(r: &mut Random) -> Self { Self { owner_country: Rnd::rnd(r), target_country: Rnd::rnd(r), ordinal: Rnd::rnd(r), covered_core_states: Rnd::rnd(r), covered_controlled_states: Rnd::rnd(r), covered_worth: Rnd::rnd(r), controlled_strength_sum: Rnd::rnd(r), core_strength_sum: Rnd::rnd(r), max_state_strength: Rnd::rnd(r) } } }
impl Rnd for IntelNetworkRow { fn rnd(r: &mut Random) -> Self { Self { owner_country: Rnd::rnd(r), target_country: Rnd::rnd(r), state_id: Rnd::rnd(r), strength_raw: Rnd::rnd(r), subnetwork_selector: Rnd::rnd(r), local_strength_raw: Rnd::rnd(r), gain_raw: Rnd::rnd(r), gain_from_operatives_raw: Rnd::rnd(r), gain_from_adjacency_raw: Rnd::rnd(r), local_quiet: Rnd::rnd(r), gain_factor_raw: Rnd::rnd(r), strength_target_raw: Rnd::rnd(r), target_from_operatives_raw: Rnd::rnd(r), target_from_counterintelligence_raw: Rnd::rnd(r), subnetwork_quiet: Rnd::rnd(r) } } }
impl Rnd for CryptologyRow { fn rnd(r: &mut Random) -> Self { Self { owner_country: Rnd::rnd(r), target_country: Rnd::rnd(r), amount_raw: Rnd::rnd(r), bonus_days: Rnd::rnd(r), bonus_active: Rnd::rnd(r), decrypting: Rnd::rnd(r), ordinal: Rnd::rnd(r) } } }
impl Rnd for PropagandaEffortRow { fn rnd(r: &mut Random) -> Self { Self { slot: Rnd::rnd(r), country: Rnd::rnd(r), sequence: Rnd::rnd(r), stability: Rnd::rnd(r), war_support: Rnd::rnd(r), derived_drift: Rnd::rnd(r) } } }
impl Rnd for StrategicOperativeRow { fn rnd(r: &mut Random) -> Self { Self { mission_rosters: Rnd::rnd(r), country: Rnd::rnd(r), slot: Rnd::rnd(r), mission_activity: Rnd::rnd(r), operation_activity: Rnd::rnd(r), trade_influence: Rnd::rnd(r), diplomatic_pressure: Rnd::rnd(r) } } }
impl Rnd for DiplomaticPressure { fn rnd(r: &mut Random) -> Self { Self { owner: Rnd::rnd(r), acceptance: Rnd::rnd(r), tension: Rnd::rnd(r) } } }
impl Rnd for TradeInfluence { fn rnd(r: &mut Random) -> Self { Self { owner: Rnd::rnd(r), value: Rnd::rnd(r) } } }
impl Rnd for OperativeMissionRow { fn rnd(r: &mut Random) -> Self { Self { active_effect: Rnd::rnd(r), pending_effect: Rnd::rnd(r), map_selected: Rnd::rnd(r), map_warning: Rnd::rnd(r), roster_country: Rnd::rnd(r), id: Rnd::rnd(r), ordinal: Rnd::rnd(r), owner_country: Rnd::rnd(r), assignment: Rnd::rnd(r), cooldown_kind: Rnd::rnd(r), cooldown_start_hour: Rnd::rnd(r), cooldown_end_hour: Rnd::rnd(r), variant: Rnd::rnd(r), target_country: Rnd::rnd(r), target_state: Rnd::rnd(r), ideology: Rnd::rnd(r), pending_variant: Rnd::rnd(r), pending_country: Rnd::rnd(r), pending_state: Rnd::rnd(r), pending_ideology: Rnd::rnd(r), portrait: Rnd::rnd(r), root_out_country_factor: Rnd::rnd(r), root_out_operative_factor: Rnd::rnd(r), root_out_nationality: Rnd::rnd(r) } } }
impl Rnd for OperativeEffect { fn rnd(r: &mut Random) -> Self { Self { owned_states: Rnd::rnd(r), network_gain_scale: Rnd::rnd(r), trade_opinion: Rnd::rnd(r), modifiers: Rnd::rnd(r) } } }
impl Rnd for OperativeEffectModifier { fn rnd(r: &mut Random) -> Self { Self { key: Rnd::rnd(r), value: Rnd::rnd(r), sources: Rnd::rnd(r) } } }
impl Rnd for OperativeMembershipRow { fn rnd(r: &mut Random) -> Self { Self { id: Rnd::rnd(r), owner_country: Rnd::rnd(r), roster_country: Rnd::rnd(r), roster_kind: Rnd::rnd(r), legacy_description_length: Rnd::rnd(r), assignment: Rnd::rnd(r), experience_raw: Rnd::rnd(r), skill: Rnd::rnd(r), capturer_country: Rnd::rnd(r), captured_hour: Rnd::rnd(r), action_variant: Rnd::rnd(r), ordinal: Rnd::rnd(r), target_country: Rnd::rnd(r), operation: Rnd::rnd(r), name: Rnd::rnd(r), cooldown_kind: Rnd::rnd(r), cooldown_start_hour: Rnd::rnd(r), cooldown_end_hour: Rnd::rnd(r) } } }
impl Rnd for AgencyUpgradeLevelRow { fn rnd(r: &mut Random) -> Self { Self { country: Rnd::rnd(r), ordinal: Rnd::rnd(r), definition_pointer: Rnd::rnd(r), branch_pointer: Rnd::rnd(r), upgrade_token: Rnd::rnd(r), branch_token: Rnd::rnd(r), level: Rnd::rnd(r), identity_status: Rnd::rnd(r) } } }
impl Rnd for IntelligenceAgencyRow { fn rnd(r: &mut Random) -> Self { Self { country: Rnd::rnd(r), upgrade_progress_raw: Rnd::rnd(r), defense_raw: Rnd::rnd(r), active_count: Rnd::rnd(r), admission_ceiling: Rnd::rnd(r), unknown_f0: Rnd::rnd(r), name: Rnd::rnd(r), created: Rnd::rnd(r), upgrade_token: Rnd::rnd(r), upgrade_branch_token: Rnd::rnd(r), upgrade_level: Rnd::rnd(r), upgrade_identity_status: Rnd::rnd(r), upgrade_time_modifier_raw: Rnd::rnd(r), upgrade_factory_use_raw: Rnd::rnd(r), upgrade_factories_available: Rnd::rnd(r), upgrade_shared_slots: Rnd::rnd(r) } } }
impl Rnd for ActiveAbilityRow { fn rnd(r: &mut Random) -> Self { Self { country: Rnd::rnd(r), ordinal: Rnd::rnd(r), scope_country: Rnd::rnd(r), token: Rnd::rnd(r), caster: Rnd::rnd(r), strategic_region: Rnd::rnd(r), division_count: Rnd::rnd(r), activation_hour: Rnd::rnd(r), phase: Rnd::rnd(r), allocate_cost: Rnd::rnd(r), allocated_command_power: Rnd::rnd(r), duration_hours: Rnd::rnd(r), cooldown_hours: Rnd::rnd(r), target_kind: Rnd::rnd(r) } } }
impl Rnd for UnitLeaderTraitExperienceRow { fn rnd(r: &mut Random) -> Self { Self { leader_reference: Rnd::rnd(r), list: Rnd::rnd(r), ordinal: Rnd::rnd(r), token_id: Rnd::rnd(r), definition_ordinal: Rnd::rnd(r), experience: Rnd::rnd(r) } } }
impl Rnd for UnitLeaderTraitRow { fn rnd(r: &mut Random) -> Self { Self { leader_reference: Rnd::rnd(r), ordinal: Rnd::rnd(r), token_id: Rnd::rnd(r), definition_ordinal: Rnd::rnd(r), token: Rnd::rnd(r) } } }
impl Rnd for UnitLeaderRow { fn rnd(r: &mut Random) -> Self { Self { reference_type: Rnd::rnd(r), id: Rnd::rnd(r), character_type: Rnd::rnd(r), character_id: Rnd::rnd(r), category: Rnd::rnd(r), experience: Rnd::rnd(r), kind: Rnd::rnd(r), skill_status: Rnd::rnd(r), skill_valid: Rnd::rnd(r), skill_level: Rnd::rnd(r), skill_required_experience: Rnd::rnd(r), skill_category: Rnd::rnd(r), components: Rnd::rnd(r), inherited_text_a: Rnd::rnd(r), inherited_text_b: Rnd::rnd(r), owner: Rnd::rnd(r), captured: Rnd::rnd(r), visibility_choice: Rnd::rnd(r), template_visibility: Rnd::rnd(r), exile_country: Rnd::rnd(r), codename: Rnd::rnd(r), formation_reference: Rnd::rnd(r), visible_state: Rnd::rnd(r), visible_origin: Rnd::rnd(r), deployment_command_power: Rnd::rnd(r) } } }
impl Rnd for AdvisorRoleRow { fn rnd(r: &mut Random) -> Self { Self { character: Rnd::rnd(r), country: Rnd::rnd(r), ordinal: Rnd::rnd(r), key: Rnd::rnd(r), idea: Rnd::rnd(r), slot: Rnd::rnd(r), modifier_cache: Rnd::rnd(r), tooltip_keys: Rnd::rnd(r) } } }
impl Rnd for AdvisorModifierCache { fn rnd(r: &mut Random) -> Self { Self { entries: Rnd::rnd(r) } } }
impl Rnd for CachedModifier { fn rnd(r: &mut Random) -> Self { Self { definition: Rnd::rnd(r), value: Rnd::rnd(r) } } }
impl Rnd for CountryLeaderRoleRow { fn rnd(r: &mut Random) -> Self { Self { character: Rnd::rnd(r), country: Rnd::rnd(r), ideology: Rnd::rnd(r), current_ideology: Rnd::rnd(r) } } }
impl Rnd for CharacterRow { fn rnd(r: &mut Random) -> Self { Self { id: Rnd::rnd(r), country: Rnd::rnd(r), name_token_id: Rnd::rnd(r), gender: Rnd::rnd(r), roster: Rnd::rnd(r), ordinal: Rnd::rnd(r), name: Rnd::rnd(r), token: Rnd::rnd(r), template_present: Rnd::rnd(r), template_tag: Rnd::rnd(r), template_file: Rnd::rnd(r), template_line: Rnd::rnd(r), template_generated: Rnd::rnd(r) } } }
impl Rnd for NuclearStrikeRow { fn rnd(r: &mut Random) -> Self { Self { id: Rnd::rnd(r), hour: Rnd::rnd(r), launcher: Rnd::rnd(r), nuke_type: Rnd::rnd(r), province: Rnd::rnd(r), state: Rnd::rnd(r), owner: Rnd::rnd(r), controller: Rnd::rnd(r), war_support: Rnd::rnd(r), buildings: Rnd::rnd(r), units: Rnd::rnd(r), equipment: Rnd::rnd(r), refusals: Rnd::rnd(r), wings: Rnd::rnd(r) } } }
impl Rnd for NuclearWingLoss { fn rnd(r: &mut Random) -> Self { Self { country: Rnd::rnd(r), manpower_before: Rnd::rnd(r), manpower_after: Rnd::rnd(r) } } }
impl Rnd for NuclearStrikeRefusal { fn rnd(r: &mut Random) -> Self { Self { part: Rnd::rnd(r), reason: Rnd::rnd(r), count: Rnd::rnd(r) } } }
impl Rnd for NuclearStrikePart { fn rnd(r: &mut Random) -> Self { match r.next() % 4 { 0 => Self::WarSupport, 1 => Self::Buildings, 2 => Self::Units, _ => Self::Equipment } } }
impl Rnd for NuclearEquipmentLoss { fn rnd(r: &mut Random) -> Self { Self { country: Rnd::rnd(r), wing: Rnd::rnd(r), variant: Rnd::rnd(r), amount_raw: Rnd::rnd(r) } } }
impl Rnd for NuclearUnitDamage { fn rnd(r: &mut Random) -> Self { Self { handle: Rnd::rnd(r), class: Rnd::rnd(r), owner: Rnd::rnd(r), strength_before: Rnd::rnd(r), strength_after: Rnd::rnd(r), organisation_before: Rnd::rnd(r), organisation_after: Rnd::rnd(r), manpower_before: Rnd::rnd(r), manpower_after: Rnd::rnd(r) } } }
impl Rnd for NuclearBuildingDamage { fn rnd(r: &mut Random) -> Self { Self { state: Rnd::rnd(r), province: Rnd::rnd(r), controller: Rnd::rnd(r), building_type: Rnd::rnd(r), amount_raw: Rnd::rnd(r) } } }
impl Rnd for NuclearWarSupport { fn rnd(r: &mut Random) -> Self { Self { country: Rnd::rnd(r), before_raw: Rnd::rnd(r), after_raw: Rnd::rnd(r) } } }
impl Rnd for MapEventsRow { fn rnd(r: &mut Random) -> Self { Self { epoch: Rnd::rnd(r), from_hour: Rnd::rnd(r), to_hour: Rnd::rnd(r), first_sequence: Rnd::rnd(r), next_sequence: Rnd::rnd(r), health: Rnd::rnd(r), events: Rnd::rnd(r) } } }
impl Rnd for MapEvent { fn rnd(r: &mut Random) -> Self { Self { sequence: Rnd::rnd(r), hour: Rnd::rnd(r), payload: Rnd::rnd(r) } } }
impl Rnd for MapEventPayload { fn rnd(r: &mut Random) -> Self { match r.next() % 8 { 0 => Self::FakeDivisionRevealed(Rnd::rnd(r)), 1 => Self::RailwayGunOverrun(Rnd::rnd(r)), 2 => Self::CriticalShoreBombardment(Rnd::rnd(r)), 3 => Self::GeneralCaptured(Rnd::rnd(r)), 4 => Self::ParadropLanding(Rnd::rnd(r)), 5 => Self::ResistanceActivity(Rnd::rnd(r)), 6 => Self::BuildingDamage(Rnd::rnd(r)), _ => Self::ScriptedMapRefresh(Rnd::rnd(r)) } } }
impl Rnd for MapEventBuildingDamage { fn rnd(r: &mut Random) -> Self { Self { building_type: Rnd::rnd(r), province: Rnd::rnd(r), controller: Rnd::rnd(r), reason: Rnd::rnd(r) } } }
impl Rnd for MapEventBuildingReason { fn rnd(r: &mut Random) -> Self { match r.next() % 5 { 0 => Self::Bombed, 1 => Self::Sabotaged, 2 => Self::Collateral, 3 => Self::Repaired, _ => Self::Scorched } } }
impl Rnd for MapEventResistance { fn rnd(r: &mut Random) -> Self { Self { province: Rnd::rnd(r), controller: Rnd::rnd(r), overlord: Rnd::rnd(r), key: Rnd::rnd(r) } } }
impl Rnd for MapEventParadrop { fn rnd(r: &mut Random) -> Self { Self { province: Rnd::rnd(r), country: Rnd::rnd(r), lost: Rnd::rnd(r), fog: Rnd::rnd(r) } } }
impl Rnd for MapEventGeneralCapture { fn rnd(r: &mut Random) -> Self { Self { owner: Rnd::rnd(r), captor: Rnd::rnd(r), province: Rnd::rnd(r) } } }
impl Rnd for MapEventCriticalBombardment { fn rnd(r: &mut Random) -> Self { Self { province: Rnd::rnd(r) } } }
impl Rnd for MapEventUnitIntel { fn rnd(r: &mut Random) -> Self { Self { owner: Rnd::rnd(r), anchor_province: Rnd::rnd(r), visibility_province: Rnd::rnd(r), fog: Rnd::rnd(r), intel: Rnd::rnd(r) } } }
impl Rnd for MapEventIntelEntry { fn rnd(r: &mut Random) -> Self { Self { country: Rnd::rnd(r), level: Rnd::rnd(r) } } }
impl Rnd for ProductionLineModifiersRow { fn rnd(r: &mut Random) -> Self { Self { line: Rnd::rnd(r), country: Rnd::rnd(r), variant: Rnd::rnd(r), organisation: Rnd::rnd(r), kind: Rnd::rnd(r), active_factories: Rnd::rnd(r), resource_penalty_raw: Rnd::rnd(r), organisation_dirty: Rnd::rnd(r), conversion: Rnd::rnd(r), licensed: Rnd::rnd(r), conversion_output: Rnd::rnd(r), refit_output: Rnd::rnd(r), naval_efficiency: Rnd::rnd(r), naval_output: Rnd::rnd(r), bonuses: Rnd::rnd(r), factory_efficiencies: Rnd::rnd(r), converting: Rnd::rnd(r) } } }
impl Rnd for CountryProductionModifiersRow { fn rnd(r: &mut Random) -> Self { Self { country: Rnd::rnd(r), power_raw: Rnd::rnd(r), base_start: Rnd::rnd(r), base_cap: Rnd::rnd(r), gain_raw: Rnd::rnd(r), balance_raw: Rnd::rnd(r), factory_speed: Rnd::rnd(r), retention: Rnd::rnd(r), conversion_raw: Rnd::rnd(r), trees: Rnd::rnd(r) } } }
impl Rnd for ProductionModifierTree { fn rnd(r: &mut Random) -> Self { Self { key: Rnd::rnd(r), nodes: Rnd::rnd(r), failure: Rnd::rnd(r) } } }
impl Rnd for EquipmentDestructionRow { fn rnd(r: &mut Random) -> Self { Self { country: Rnd::rnd(r), cause: Rnd::rnd(r), variant: Rnd::rnd(r), amount_raw: Rnd::rnd(r), coverage: Rnd::rnd(r), unavailable_reason: Rnd::rnd(r) } } }
impl Rnd for EquipmentDestructionCoverage { fn rnd(r: &mut Random) -> Self { match r.next() % 3 { 0 => Self::Complete, 1 => Self::SupplementalUnavailable, _ => Self::PartialInterval } } }
impl Rnd for EquipmentDestructionCause { fn rnd(r: &mut Random) -> Self { match r.next() % 27 { 0 => Self::Unknown, 1 => Self::LandCombat, 2 => Self::NavalTransport, 3 => Self::Immediate, 4 => Self::Attrition, 5 => Self::Garrison, 6 => Self::AirNuclear, 7 => Self::AirAccident, 8 => Self::AirStrategic, 9 => Self::AirMissionAa, 10 => Self::AirLandCombatCas, 11 => Self::AirRaid, 12 => Self::AirNavalAa, 13 => Self::DivisionDestroyed, 14 => Self::DivisionOverrun, 15 => Self::DivisionDeleted, 16 => Self::DivisionDisbanded, 17 => Self::DivisionCapitulation, 18 => Self::DivisionScripted, 19 => Self::DivisionTemplateRemoved, 20 => Self::ParadropDisruption, 21 => Self::DivisionMerged, 22 => Self::ExileEquipment, 23 => Self::VolunteerReturnEquipment, 24 => Self::CapitulationEscapeEquipment, 25 => Self::ScriptedEquipmentFraction, _ => Self::ScriptedStockpileFraction } } }
impl Rnd for MarketEventRow { fn rnd(r: &mut Random) -> Self { Self { id: Rnd::rnd(r), occurrence: Rnd::rnd(r), hour: Rnd::rnd(r), agreement: Rnd::rnd(r), country: Rnd::rnd(r), receiver: Rnd::rnd(r), kind: Rnd::rnd(r), mode: Rnd::rnd(r), ordinal: Rnd::rnd(r), variant: Rnd::rnd(r), amount_raw: Rnd::rnd(r), auxiliary_raw: Rnd::rnd(r), total_raw: Rnd::rnd(r), lost_total_raw: Rnd::rnd(r), date: Rnd::rnd(r), flags: Rnd::rnd(r) } } }
impl Rnd for LendLeaseAgreementRow { fn rnd(r: &mut Random) -> Self { Self { country: Rnd::rnd(r), id: Rnd::rnd(r), receiver: Rnd::rnd(r), revision: Rnd::rnd(r), active_since: Rnd::rnd(r), last_delivery: Rnd::rnd(r), monthly: Rnd::rnd(r), percentage: Rnd::rnd(r), once: Rnd::rnd(r), delivered: Rnd::rnd(r), sunk: Rnd::rnd(r), fuel_daily_raw: Rnd::rnd(r), fuel_percentage_raw: Rnd::rnd(r), fuel_sent_raw: Rnd::rnd(r), fuel_sunk_raw: Rnd::rnd(r), last_fuel_delivered_raw: Rnd::rnd(r) } } }
impl Rnd for MarketVariable { fn rnd(r: &mut Random) -> Self { Self { name: Rnd::rnd(r), amount_raw: Rnd::rnd(r) } } }
impl Rnd for MarketSubsidy { fn rnd(r: &mut Random) -> Self { Self { cic_raw: Rnd::rnd(r), archetype: Rnd::rnd(r), kind: Rnd::rnd(r), targets: Rnd::rnd(r), trigger: Rnd::rnd(r) } } }
impl Rnd for MarketPriceLevel { fn rnd(r: &mut Random) -> Self { Self { variant: Rnd::rnd(r), level: Rnd::rnd(r) } } }
impl Rnd for MarketPool { fn rnd(r: &mut Random) -> Self { Self { allow_zero: Rnd::rnd(r), items: Rnd::rnd(r) } } }
impl Rnd for MarketEquipment { fn rnd(r: &mut Random) -> Self { Self { variant: Rnd::rnd(r), amount_raw: Rnd::rnd(r) } } }
impl Rnd for MarketContractTermsRow { fn rnd(r: &mut Random) -> Self { Self { runtime: Rnd::rnd(r), variables: Rnd::rnd(r), variable_state: Rnd::rnd(r), country: Rnd::rnd(r), id: Rnd::rnd(r), kind: Rnd::rnd(r), buyer: Rnd::rnd(r), speed: Rnd::rnd(r), equipment: Rnd::rnd(r), prices: Rnd::rnd(r), price_levels: Rnd::rnd(r), subsidies: Rnd::rnd(r) } } }
impl Rnd for MarketContractRuntime { fn rnd(r: &mut Random) -> Self { Self { route_equipment: Rnd::rnd(r), route_length: Rnd::rnd(r), route_type: Rnd::rnd(r), route_request: Rnd::rnd(r), route_sunk_convoys_raw: Rnd::rnd(r), period_days: Rnd::rnd(r), meta_cic_raw: Rnd::rnd(r), meta_convoys_raw: Rnd::rnd(r), meta_efficiency_raw: Rnd::rnd(r), history_factory_raw: Rnd::rnd(r), history_equipment_raw: Rnd::rnd(r), history_collected_raw: Rnd::rnd(r) } } }
impl Rnd for CountryMarketRow { fn rnd(r: &mut Random) -> Self { Self { country: Rnd::rnd(r), inventory: Rnd::rnd(r), prices: Rnd::rnd(r), subsidies: Rnd::rnd(r), subsidy_total_raw: Rnd::rnd(r), auto_accept_market_access: Rnd::rnd(r), auto_send_market_access: Rnd::rnd(r), auto_accept_purchase: Rnd::rnd(r) } } }
impl Rnd for IndustrialOrganisationPoliciesRow { fn rnd(r: &mut Random) -> Self { Self { country: Rnd::rnd(r), policies: Rnd::rnd(r), cost_modifier_raw: Rnd::rnd(r) } } }
impl Rnd for game_values::industrial_organisations::Policy { fn rnd(r: &mut Random) -> Self { Self { token: Rnd::rnd(r), cost: Rnd::rnd(r), days: Rnd::rnd(r), country: Rnd::rnd(r), name: Rnd::rnd(r), cached_score_raw: Rnd::rnd(r) } } }
impl Rnd for IndustrialOrganisationDetailsRow { fn rnd(r: &mut Random) -> Self { Self { organisation: Rnd::rnd(r), country: Rnd::rnd(r), state: Rnd::rnd(r), unlocked: Rnd::rnd(r), queued: Rnd::rnd(r), allowed_policies: Rnd::rnd(r), tasks: Rnd::rnd(r), variables: Rnd::rnd(r), flags: Rnd::rnd(r) } } }
impl Rnd for game_values::script_flag::Row { fn rnd(r: &mut Random) -> Self { Self { token: Rnd::rnd(r), set_hour: Rnd::rnd(r), value: Rnd::rnd(r), remaining_days: Rnd::rnd(r) } } }
impl Rnd for game_values::industrial_organisations::Variables { fn rnd(r: &mut Random) -> Self { Self { seed: Rnd::rnd(r), entries: Rnd::rnd(r) } } }
impl Rnd for game_values::industrial_organisations::Variable { fn rnd(r: &mut Random) -> Self { Self { name: Rnd::rnd(r), value_raw: Rnd::rnd(r) } } }
impl Rnd for game_values::industrial_organisations::Task { fn rnd(r: &mut Random) -> Self { Self { technology: Rnd::rnd(r), line: Rnd::rnd(r) } } }
impl Rnd for game_values::industrial_organisations::Technology { fn rnd(r: &mut Random) -> Self { Self { country: Rnd::rnd(r), handle: Rnd::rnd(r), index: Rnd::rnd(r), token: Rnd::rnd(r) } } }
impl Rnd for game_values::industrial_organisations::State { fn rnd(r: &mut Random) -> Self { Self { research_bonus_raw: Rnd::rnd(r), task_capacity: Rnd::rnd(r), research_assign_cost_raw: Rnd::rnd(r), production_assign_cost_raw: Rnd::rnd(r), design_team_change_cost: Rnd::rnd(r), funds_gain_factor_raw: Rnd::rnd(r), size_cost_factor_raw: Rnd::rnd(r), funds_raw: Rnd::rnd(r), size: Rnd::rnd(r), points: Rnd::rnd(r), upgrades: Rnd::rnd(r), queue_index: Rnd::rnd(r), policy: Rnd::rnd(r), cooldown_hour: Rnd::rnd(r), source_location: Rnd::rnd(r) } } }
impl Rnd for DesignObserverContextRow { fn rnd(r: &mut Random) -> Self { Self { fog: Rnd::rnd(r) } } }
impl Rnd for VariantBonusSnapshotRow { fn rnd(r: &mut Random) -> Self { Self { id: Rnd::rnd(r), source: Rnd::rnd(r), trait_name: Rnd::rnd(r) } } }
impl Rnd for game_values::equipment::VariantBonusSource { fn rnd(r: &mut Random) -> Self { Self { named: Rnd::rnd(r), idea: Rnd::rnd(r), idea_token: Rnd::rnd(r), stats: Rnd::rnd(r), terrain_attrition: Rnd::rnd(r), trait_name: Rnd::rnd(r) } } }
impl Rnd for game_values::equipment::VariantStatEntry { fn rnd(r: &mut Random) -> Self { Self { index: Rnd::rnd(r), value: Rnd::rnd(r) } } }
impl Rnd for game_values::equipment::VariantNamedBonus { fn rnd(r: &mut Random) -> Self { Self { owner: Rnd::rnd(r), handle: Rnd::rnd(r), name: Rnd::rnd(r), description: Rnd::rnd(r) } } }
impl Rnd for EquipmentAvailabilityRow { fn rnd(r: &mut Random) -> Self { Self { country: Rnd::rnd(r), archetype: Rnd::rnd(r), token: Rnd::rnd(r), state: Rnd::rnd(r) } } }
impl Rnd for LogisticsEquipmentRow { fn rnd(r: &mut Random) -> Self { Self { country: Rnd::rnd(r), archetype: Rnd::rnd(r), token: Rnd::rnd(r), balance_raw: Rnd::rnd(r), stock_raw: Rnd::rnd(r), available_raw: Rnd::rnd(r) } } }
impl Rnd for DeploymentEquipmentRow { fn rnd(r: &mut Random) -> Self { Self { line: Rnd::rnd(r), ordinal: Rnd::rnd(r), variant_handle: Rnd::rnd(r), amount_raw: Rnd::rnd(r) } } }
impl Rnd for DeploymentManpowerRow { fn rnd(r: &mut Random) -> Self { Self { line: Rnd::rnd(r), side: Rnd::rnd(r), ordinal: Rnd::rnd(r), source_country: Rnd::rnd(r), amount: Rnd::rnd(r) } } }
impl Rnd for DeploymentLineRow { fn rnd(r: &mut Random) -> Self { Self { handle: Rnd::rnd(r), conveyor: Rnd::rnd(r), country: Rnd::rnd(r), ordinal: Rnd::rnd(r), name_order: Rnd::rnd(r), amount: Rnd::rnd(r), training_raw: Rnd::rnd(r), max_training_raw: Rnd::rnd(r), max_manpower: Rnd::rnd(r), allow_zero_entries: Rnd::rnd(r), equipment_allocations: Rnd::rnd(r), distributable_priority: Rnd::rnd(r), halting_reason_present: Rnd::rnd(r), halting_reason: Rnd::rnd(r), custom_name: Rnd::rnd(r), custom_flag_a: Rnd::rnd(r), custom_flag_b: Rnd::rnd(r) } } }
impl Rnd for DeploymentConveyorRow { fn rnd(r: &mut Random) -> Self { Self { handle: Rnd::rnd(r), country: Rnd::rnd(r), ordinal: Rnd::rnd(r), template: Rnd::rnd(r), amount: Rnd::rnd(r), location: Rnd::rnd(r), priority: Rnd::rnd(r), role_token: Rnd::rnd(r), closed: Rnd::rnd(r), name: Rnd::rnd(r), exile_country: Rnd::rnd(r) } } }
impl Rnd for ProductionLicenseRecordRow { fn rnd(r: &mut Random) -> Self { Self { owner: Rnd::rnd(r), ordinal: Rnd::rnd(r), giver: Rnd::rnd(r), lended_cic: Rnd::rnd(r), required_cic: Rnd::rnd(r), start_date: Rnd::rnd(r), parent: Rnd::rnd(r), operand_raw: Rnd::rnd(r), equipment: Rnd::rnd(r) } } }
impl Rnd for ProductionLicenseRow { fn rnd(r: &mut Random) -> Self { Self { country: Rnd::rnd(r), ordinal: Rnd::rnd(r), variant: Rnd::rnd(r) } } }
impl Rnd for StockpileArchetypeRow { fn rnd(r: &mut Random) -> Self { Self { canonical_slot: Rnd::rnd(r), archetype: Rnd::rnd(r), units: Rnd::rnd(r) } } }
impl Rnd for TradeRouteRow { fn rnd(r: &mut Random) -> Self { Self { country: Rnd::rnd(r), class: Rnd::rnd(r), other: Rnd::rnd(r), kind: Rnd::rnd(r), from: Rnd::rnd(r), to: Rnd::rnd(r), path: Rnd::rnd(r), source_state: Rnd::rnd(r), destination_state: Rnd::rnd(r) } } }
impl Rnd for StrategicRegionWeightRow { fn rnd(r: &mut Random) -> Self { Self { region: Rnd::rnd(r), weight: Rnd::rnd(r) } } }
impl Rnd for RegionalConvoyEfficiencyRow { fn rnd(r: &mut Random) -> Self { Self { country: Rnd::rnd(r), region: Rnd::rnd(r), efficiency: Rnd::rnd(r) } } }
impl Rnd for ConvoyClientRow { fn rnd(r: &mut Random) -> Self { Self { owner_ordinal: Rnd::rnd(r), other_ordinal: Rnd::rnd(r), handle: Rnd::rnd(r), category: Rnd::rnd(r), owner: Rnd::rnd(r), other: Rnd::rnd(r), route_class: Rnd::rnd(r), route_country: Rnd::rnd(r), route_other: Rnd::rnd(r), bad: Rnd::rnd(r), convoys_assigned: Rnd::rnd(r), convoys_required: Rnd::rnd(r), efficiency_a: Rnd::rnd(r), efficiency_b: Rnd::rnd(r), convoys_base: Rnd::rnd(r) } } }
impl Rnd for StateTemporaryResourceRow { fn rnd(r: &mut Random) -> Self { Self { state: Rnd::rnd(r), resource: Rnd::rnd(r), amount: Rnd::rnd(r) } } }
impl Rnd for CountryOilFactorRow { fn rnd(r: &mut Random) -> Self { Self { country: Rnd::rnd(r), factor: Rnd::rnd(r) } } }
impl Rnd for ResourceRightRow { fn rnd(r: &mut Random) -> Self { Self { ordinal: Rnd::rnd(r), state: Rnd::rnd(r), resource: Rnd::rnd(r), holder: Rnd::rnd(r) } } }
impl Rnd for ResourceOriginRow { fn rnd(r: &mut Random) -> Self { Self { ordinal: Rnd::rnd(r), state: Rnd::rnd(r), country: Rnd::rnd(r), list: Rnd::rnd(r), efficiency: Rnd::rnd(r), route_factor: Rnd::rnd(r), local_resources_factor: Rnd::rnd(r), bad: Rnd::rnd(r), convoys_assigned: Rnd::rnd(r), convoys_required: Rnd::rnd(r), convoys_base: Rnd::rnd(r) } } }
impl Rnd for CountryBuildingResourceRow { fn rnd(r: &mut Random) -> Self { Self { country: Rnd::rnd(r), ordinal: Rnd::rnd(r), entry: Rnd::rnd(r), building: Rnd::rnd(r), count: Rnd::rnd(r), resource: Rnd::rnd(r), amount: Rnd::rnd(r) } } }
impl Rnd for StateResourceRow { fn rnd(r: &mut Random) -> Self { Self { state: Rnd::rnd(r), resource: Rnd::rnd(r), pool: Rnd::rnd(r), additive: Rnd::rnd(r), factor: Rnd::rnd(r), cost: Rnd::rnd(r) } } }
impl Rnd for StateBuildingInputRow { fn rnd(r: &mut Random) -> Self { Self { state: Rnd::rnd(r), owner: Rnd::rnd(r), controller: Rnd::rnd(r), extra_shared_slots: Rnd::rnd(r), local_building_slots: Rnd::rnd(r), local_building_slots_factor: Rnd::rnd(r), global_building_slots: Rnd::rnd(r), global_building_slots_factor: Rnd::rnd(r), local_factories: Rnd::rnd(r), local_factory_energy_consumption: Rnd::rnd(r), local_factory_energy_consumption_per_infrastructure: Rnd::rnd(r), factory_energy_consumption: Rnd::rnd(r), factory_energy_factor: Rnd::rnd(r) } } }
impl Rnd for StateResourceInputRow { fn rnd(r: &mut Random) -> Self { Self { local_manpower: Rnd::rnd(r), local_noncore_manpower: Rnd::rnd(r), recruitment_add: Rnd::rnd(r), recruitment_factor: Rnd::rnd(r), state: Rnd::rnd(r), gate: Rnd::rnd(r), global_factor: Rnd::rnd(r), origin: Rnd::rnd(r), infrastructure_level: Rnd::rnd(r), infrastructure_modifier: Rnd::rnd(r), supply_route: Rnd::rnd(r) } } }
impl Rnd for RailwayConstructionRow { fn rnd(r: &mut Random) -> Self { Self { id: Rnd::rnd(r), country: Rnd::rnd(r), queue_ordinal: Rnd::rnd(r), active_factories: Rnd::rnd(r), cost: Rnd::rnd(r), speed: Rnd::rnd(r), produced: Rnd::rnd(r), priority: Rnd::rnd(r), amount: Rnd::rnd(r), created_hour: Rnd::rnd(r), base_level: Rnd::rnd(r), target_level: Rnd::rnd(r), cancelled: Rnd::rnd(r), current_segment: Rnd::rnd(r), remaining_cost: Rnd::rnd(r), route: Rnd::rnd(r) } } }
impl Rnd for BuildingConstructionRow { fn rnd(r: &mut Random) -> Self { Self { id: Rnd::rnd(r), country: Rnd::rnd(r), queue_ordinal: Rnd::rnd(r), active_factories: Rnd::rnd(r), cost: Rnd::rnd(r), speed: Rnd::rnd(r), produced: Rnd::rnd(r), priority: Rnd::rnd(r), amount: Rnd::rnd(r), created_hour: Rnd::rnd(r), building_type: Rnd::rnd(r), target_flags: Rnd::rnd(r), target_location: Rnd::rnd(r), target_state: Rnd::rnd(r), target_country: Rnd::rnd(r), repair_levels: Rnd::rnd(r) } } }
impl Rnd for StateBaseResourceRow { fn rnd(r: &mut Random) -> Self { Self { state: Rnd::rnd(r), resource: Rnd::rnd(r), ordinal: Rnd::rnd(r), amount: Rnd::rnd(r) } } }
impl Rnd for BuildingRow { fn rnd(r: &mut Random) -> Self { Self { location: Rnd::rnd(r), building_type: Rnd::rnd(r), ordinal: Rnd::rnd(r), status_flags: Rnd::rnd(r), country: Rnd::rnd(r), level: Rnd::rnd(r), healthy_level: Rnd::rnd(r), partial_health: Rnd::rnd(r), active: Rnd::rnd(r) } } }
impl Rnd for PurchaseContractRow { fn rnd(r: &mut Random) -> Self { Self { id: Rnd::rnd(r), seller: Rnd::rnd(r), buyer: Rnd::rnd(r), speed: Rnd::rnd(r), convoys_assigned: Rnd::rnd(r), convoys_total: Rnd::rnd(r), route_efficiency_sum_raw: Rnd::rnd(r), route_days: Rnd::rnd(r), factory_cic_progress_raw: Rnd::rnd(r), equipment_transfer_progress_raw: Rnd::rnd(r), collected_raw: Rnd::rnd(r), completed_deliveries: Rnd::rnd(r) } } }
impl Rnd for ResourceExchangeRow { fn rnd(r: &mut Random) -> Self { Self { id: Rnd::rnd(r), exporter: Rnd::rnd(r), importer: Rnd::rnd(r), resource: Rnd::rnd(r), import_ordinal: Rnd::rnd(r), export_ordinal: Rnd::rnd(r), convoys_assigned: Rnd::rnd(r), convoys_required: Rnd::rnd(r), efficiency_a: Rnd::rnd(r), efficiency_b: Rnd::rnd(r), delivered: Rnd::rnd(r), required_factories: Rnd::rnd(r), assigned_factories: Rnd::rnd(r), no_trade_influence: Rnd::rnd(r), no_resources: Rnd::rnd(r) } } }
impl Rnd for CountryResourceRow { fn rnd(r: &mut Random) -> Self { Self { country: Rnd::rnd(r), resource: Rnd::rnd(r), produced: Rnd::rnd(r), adjustment: Rnd::rnd(r), imported: Rnd::rnd(r), used: Rnd::rnd(r), special_total: Rnd::rnd(r), production_demand: Rnd::rnd(r), to_export: Rnd::rnd(r), base_export: Rnd::rnd(r), exported: Rnd::rnd(r) } } }
impl Rnd for ResourceDefinitionRow { fn rnd(r: &mut Random) -> Self { Self { id: Rnd::rnd(r), token: Rnd::rnd(r), active: Rnd::rnd(r), factory_cost: Rnd::rnd(r) } } }
impl Rnd for CountryFactoriesRow { fn rnd(r: &mut Random) -> Self { Self { country: Rnd::rnd(r), military_levels: Rnd::rnd(r), military_total_raw: Rnd::rnd(r), military_controlled_raw: Rnd::rnd(r), military_owned_raw: Rnd::rnd(r), military_damaged_raw: Rnd::rnd(r), military_used: Rnd::rnd(r), military_unavailable: Rnd::rnd(r), military_from_subjects: Rnd::rnd(r), military_to_overlord: Rnd::rnd(r), military_from_others: Rnd::rnd(r), military_to_others: Rnd::rnd(r), naval_levels: Rnd::rnd(r), naval_total_raw: Rnd::rnd(r), naval_controlled_raw: Rnd::rnd(r), naval_owned_raw: Rnd::rnd(r), naval_damaged_raw: Rnd::rnd(r), naval_used: Rnd::rnd(r), naval_unavailable: Rnd::rnd(r), naval_from_subjects: Rnd::rnd(r), naval_to_overlord: Rnd::rnd(r), naval_from_others: Rnd::rnd(r), naval_to_others: Rnd::rnd(r), civilian_levels: Rnd::rnd(r), civilian_total_raw: Rnd::rnd(r), civilian_controlled_raw: Rnd::rnd(r), civilian_owned_raw: Rnd::rnd(r), civilian_damaged_raw: Rnd::rnd(r), civilian_used: Rnd::rnd(r), civilian_unavailable: Rnd::rnd(r), civilian_from_subjects: Rnd::rnd(r), civilian_to_overlord: Rnd::rnd(r), civilian_from_others: Rnd::rnd(r), civilian_to_others: Rnd::rnd(r), civilian_license_exports: Rnd::rnd(r), civilian_trade_exports: Rnd::rnd(r), consumer_goods: Rnd::rnd(r), special_projects: Rnd::rnd(r), license_imports: Rnd::rnd(r), trade_imports: Rnd::rnd(r), contract_payments: Rnd::rnd(r), sinks: Rnd::rnd(r) } } }
impl Rnd for CivilianFactorySinks { fn rnd(r: &mut Random) -> Self { Self { projects: Rnd::rnd(r), projects_failure: Rnd::rnd(r), construction: Rnd::rnd(r), construction_failure: Rnd::rnd(r) } } }
impl Rnd for ConstructionFactoryUse { fn rnd(r: &mut Random) -> Self { Self { kind: Rnd::rnd(r), building_type: Rnd::rnd(r), repairing: Rnd::rnd(r), factories: Rnd::rnd(r) } } }
impl Rnd for CountryFuelConsumerRow { fn rnd(r: &mut Random) -> Self { Self { country: Rnd::rnd(r), index: Rnd::rnd(r), priority: Rnd::rnd(r), requested_raw: Rnd::rnd(r), received_raw: Rnd::rnd(r) } } }
impl Rnd for ArmyUpgradeProducedRow { fn rnd(r: &mut Random) -> Self { Self { country: Rnd::rnd(r), army: Rnd::rnd(r), delivery_ordinal: Rnd::rnd(r), ordinal: Rnd::rnd(r), equipment: Rnd::rnd(r), amount_raw: Rnd::rnd(r) } } }
impl Rnd for ArmyUpgradeDeliveryRow { fn rnd(r: &mut Random) -> Self { Self { country: Rnd::rnd(r), army: Rnd::rnd(r), ordinal: Rnd::rnd(r), status: Rnd::rnd(r), progress_raw: Rnd::rnd(r), total_progress_raw: Rnd::rnd(r), allow_zero_entries: Rnd::rnd(r) } } }
impl Rnd for ArmyUpgradeRequestRow { fn rnd(r: &mut Random) -> Self { Self { country: Rnd::rnd(r), army: Rnd::rnd(r), ordinal: Rnd::rnd(r), equipment: Rnd::rnd(r), request_raw: Rnd::rnd(r), total_raw: Rnd::rnd(r) } } }
impl Rnd for ArmyUpgradeGroupRow { fn rnd(r: &mut Random) -> Self { Self { country: Rnd::rnd(r), army: Rnd::rnd(r), priority: Rnd::rnd(r) } } }
impl Rnd for VariantUpgradeRow { fn rnd(r: &mut Random) -> Self { Self { variant: Rnd::rnd(r), source_ordinal: Rnd::rnd(r), definition_token: Rnd::rnd(r), level: Rnd::rnd(r) } } }
impl Rnd for VariantStatsRow { fn rnd(r: &mut Random) -> Self { Self { variant: Rnd::rnd(r), values: Rnd::rnd(r), organisation: Rnd::rnd(r), organisation_trait_count: Rnd::rnd(r), organisation_bonuses: Rnd::rnd(r) } } }
impl Rnd for game_values::equipment::OrganisationBonus { fn rnd(r: &mut Random) -> Self { Self { key: Rnd::rnd(r), value_raw: Rnd::rnd(r) } } }
impl Rnd for VariantModuleRow { fn rnd(r: &mut Random) -> Self { Self { variant: Rnd::rnd(r), source_ordinal: Rnd::rnd(r), slot: Rnd::rnd(r), definition_token: Rnd::rnd(r), definition_active: Rnd::rnd(r) } } }
impl Rnd for CountryUnitBonusRow { fn rnd(r: &mut Random) -> Self { Self { country: Rnd::rnd(r), ordinal: Rnd::rnd(r), source_kind: Rnd::rnd(r), source_id: Rnd::rnd(r), source_number: Rnd::rnd(r), label: Rnd::rnd(r), targets: Rnd::rnd(r) } } }
impl Rnd for UnitBonusTarget { fn rnd(r: &mut Random) -> Self { Self { category: Rnd::rnd(r), token: Rnd::rnd(r), combat_width_raw: Rnd::rnd(r), stats: Rnd::rnd(r), grants: Rnd::rnd(r) } } }
impl Rnd for UnitBonusGrant { fn rnd(r: &mut Random) -> Self { Self { category_token: Rnd::rnd(r), add: Rnd::rnd(r), display_as_percentage: Rnd::rnd(r), stats: Rnd::rnd(r) } } }
impl Rnd for UnitBonusStat { fn rnd(r: &mut Random) -> Self { Self { selector: Rnd::rnd(r), value_raw: Rnd::rnd(r) } } }
impl Rnd for CountryEquipmentModuleRow { fn rnd(r: &mut Random) -> Self { Self { country: Rnd::rnd(r), unlocked: Rnd::rnd(r), newest: Rnd::rnd(r) } } }
impl Rnd for AvailableEquipmentVariantRow { fn rnd(r: &mut Random) -> Self { Self { country: Rnd::rnd(r), roster_kind: Rnd::rnd(r), ordinal: Rnd::rnd(r), variant: Rnd::rnd(r) } } }
impl Rnd for SubunitDesignRow { fn rnd(r: &mut Random) -> Self { Self { scope: Rnd::rnd(r), token: Rnd::rnd(r), design: Rnd::rnd(r), listing: Rnd::rnd(r), cost_modifier: Rnd::rnd(r), adjusters: Rnd::rnd(r) } } }
impl Rnd for SubunitAdjuster { fn rnd(r: &mut Random) -> Self { Self { attack: Rnd::rnd(r), defence: Rnd::rnd(r), movement: Rnd::rnd(r) } } }
impl Rnd for SubunitListing { fn rnd(r: &mut Random) -> Self { Self { ordinal: Rnd::rnd(r), unlocked: Rnd::rnd(r), module_needs: Rnd::rnd(r) } } }
impl Rnd for SubunitModuleNeed { fn rnd(r: &mut Random) -> Self { Self { group: Rnd::rnd(r), token: Rnd::rnd(r), amount: Rnd::rnd(r) } } }
impl Rnd for SubunitDesign { fn rnd(r: &mut Random) -> Self { Self { stats: Rnd::rnd(r), transport: Rnd::rnd(r), fuel_factor: Rnd::rnd(r), combat_width: Rnd::rnd(r), group: Rnd::rnd(r), types: Rnd::rnd(r), affects_speed: Rnd::rnd(r), requirements: Rnd::rnd(r), essentials: Rnd::rnd(r), categories: Rnd::rnd(r), battalion_mults: Rnd::rnd(r), fill_weights: Rnd::rnd(r) } } }
impl Rnd for ArchetypeWeight { fn rnd(r: &mut Random) -> Self { Self { archetype_token: Rnd::rnd(r), weight_raw: Rnd::rnd(r) } } }
impl Rnd for LocalSubunitRequirement { fn rnd(r: &mut Random) -> Self { Self { archetype_token: Rnd::rnd(r), amount_raw: Rnd::rnd(r) } } }
impl Rnd for CountryLocalSubunitRow { fn rnd(r: &mut Random) -> Self { Self { country: Rnd::rnd(r), token: Rnd::rnd(r), requirements: Rnd::rnd(r) } } }
impl Rnd for DivisionEquipmentRow { fn rnd(r: &mut Random) -> Self { Self { division: Rnd::rnd(r), template: Rnd::rnd(r), country: Rnd::rnd(r), ordinal: Rnd::rnd(r), variant_handle: Rnd::rnd(r), amount_raw: Rnd::rnd(r) } } }
impl Rnd for StockpileRow { fn rnd(r: &mut Random) -> Self { Self { country: Rnd::rnd(r), ordinal: Rnd::rnd(r), variant_handle: Rnd::rnd(r), amount_raw: Rnd::rnd(r) } } }
impl Rnd for LendLeaseEquipmentRow { fn rnd(r: &mut Random) -> Self { Self { giver: Rnd::rnd(r), exchange: Rnd::rnd(r), kind: Rnd::rnd(r), variant: Rnd::rnd(r), receiver: Rnd::rnd(r), amount_raw: Rnd::rnd(r) } } }
impl Rnd for CombatLogStateRow { fn rnd(r: &mut Random) -> Self { Self { viewing_country_raw: Rnd::rnd(r), prune_observed: Rnd::rnd(r) } } }
impl Rnd for CombatLogEquipmentRow { fn rnd(r: &mut Random) -> Self { Self { country: Rnd::rnd(r), group: Rnd::rnd(r), kind: Rnd::rnd(r), month: Rnd::rnd(r), variant: Rnd::rnd(r), date: Rnd::rnd(r), amount_raw: Rnd::rnd(r) } } }
impl Rnd for ProductionLineConversionRow { fn rnd(r: &mut Random) -> Self { Self { line: Rnd::rnd(r), ordinal: Rnd::rnd(r), source: Rnd::rnd(r), state: Rnd::rnd(r), latest_hour: Rnd::rnd(r) } } }
impl Rnd for ProductionLineOutputRow { fn rnd(r: &mut Random) -> Self { Self { line: Rnd::rnd(r), ordinal: Rnd::rnd(r), country: Rnd::rnd(r), variant: Rnd::rnd(r), mio: Rnd::rnd(r), units: Rnd::rnd(r), mio_credit: Rnd::rnd(r), since_hour: Rnd::rnd(r), observed_since_creation: Rnd::rnd(r), ended: Rnd::rnd(r), exact: Rnd::rnd(r), spent_raw: Rnd::rnd(r), instant_raw: Rnd::rnd(r), purpose: Rnd::rnd(r) } } }
impl Rnd for IndustrialOrganisationHistoryRow { fn rnd(r: &mut Random) -> Self { Self { organisation: Rnd::rnd(r), variant: Rnd::rnd(r), units: Rnd::rnd(r), design_hour: Rnd::rnd(r) } } }
impl Rnd for IndustrialOrganisationRow { fn rnd(r: &mut Random) -> Self { Self { organisation: Rnd::rnd(r), country: Rnd::rnd(r), ordinal: Rnd::rnd(r), owner: Rnd::rnd(r), token: Rnd::rnd(r), name: Rnd::rnd(r), icon: Rnd::rnd(r) } } }
impl Rnd for ProductionLineRow { fn rnd(r: &mut Random) -> Self { Self { handle: Rnd::rnd(r), country: Rnd::rnd(r), kind: Rnd::rnd(r), variant: Rnd::rnd(r), mio: Rnd::rnd(r), active_factories: Rnd::rnd(r), requested_factories: Rnd::rnd(r), cost_raw: Rnd::rnd(r), speed_raw: Rnd::rnd(r), produced_raw: Rnd::rnd(r), priority: Rnd::rnd(r), amount: Rnd::rnd(r), max_factories: Rnd::rnd(r), efficiency_raw: Rnd::rnd(r) } } }
impl Rnd for FuelDemandPartRow { fn rnd(r: &mut Random) -> Self { Self { country: Rnd::rnd(r), kind: Rnd::rnd(r), ident: Rnd::rnd(r), occurrence: Rnd::rnd(r), position: Rnd::rnd(r), part: Rnd::rnd(r) } } }
impl Rnd for FuelDemandPart { fn rnd(r: &mut Random) -> Self { match r.next() % 6 { 0 => Self::Division(Rnd::rnd(r)), 1 => Self::Group(Rnd::rnd(r)), 2 => Self::Fleet(Rnd::rnd(r)), 3 => Self::TaskForce(Rnd::rnd(r)), 4 => Self::Site(Rnd::rnd(r)), _ => Self::Context(Rnd::rnd(r)) } } }
impl Rnd for FuelDemandContext { fn rnd(r: &mut Random) -> Self { Self { region: Rnd::rnd(r), sums: Rnd::rnd(r) } } }
impl Rnd for FuelDemandSite { fn rnd(r: &mut Random) -> Self { Self { list: Rnd::rnd(r), ordinal: Rnd::rnd(r), base: Rnd::rnd(r), container_owner: Rnd::rnd(r), capacity_raw: Rnd::rnd(r), demilitarized: Rnd::rnd(r), wings: Rnd::rnd(r), reason: Rnd::rnd(r) } } }
impl Rnd for FuelDemandWing { fn rnd(r: &mut Random) -> Self { Self { reference: Rnd::rnd(r), owner: Rnd::rnd(r), country_override: Rnd::rnd(r), owner_reason: Rnd::rnd(r), pool_ordinal: Rnd::rnd(r), wing_ordinal: Rnd::rnd(r), name: Rnd::rnd(r), name_reason: Rnd::rnd(r), inputs: Rnd::rnd(r), context: Rnd::rnd(r), reason: Rnd::rnd(r) } } }
impl Rnd for game_values::fuel_demand::AirInputs { fn rnd(r: &mut Random) -> Self { Self { reached: Rnd::rnd(r), mission_first: Rnd::rnd(r), mission_selected: Rnd::rnd(r), mask: Rnd::rnd(r), veto: Rnd::rnd(r), counter: Rnd::rnd(r), limit: Rnd::rnd(r), override_reference: Rnd::rnd(r), override_resolved: Rnd::rnd(r), planes: Rnd::rnd(r), capacity_threshold: Rnd::rnd(r), capacity_divisor: Rnd::rnd(r), active_count: Rnd::rnd(r), base_fuel: Rnd::rnd(r), country_modifier: Rnd::rnd(r), ace: Rnd::rnd(r), ace_alive: Rnd::rnd(r), ace_assigned_wing: Rnd::rnd(r), ace_assigned_planes: Rnd::rnd(r), ace_count: Rnd::rnd(r), ace_cap: Rnd::rnd(r), ace_modifier: Rnd::rnd(r), ace_country_modifier: Rnd::rnd(r), air_weight: Rnd::rnd(r), mission_cost: Rnd::rnd(r), period: Rnd::rnd(r), region: Rnd::rnd(r), context_counts: Rnd::rnd(r), context_thresholds: Rnd::rnd(r) } } }
impl Rnd for FuelDemandUnit { fn rnd(r: &mut Random) -> Self { Self { reference: Rnd::rnd(r), parent: Rnd::rnd(r), ordinal: Rnd::rnd(r), owners: Rnd::rnd(r), rate_raw: Rnd::rnd(r), reason: Rnd::rnd(r), name: Rnd::rnd(r), name_reason: Rnd::rnd(r), group: Rnd::rnd(r), group_reason: Rnd::rnd(r) } } }
impl Rnd for FuelDemandFleet { fn rnd(r: &mut Random) -> Self { Self { reference: Rnd::rnd(r), name: Rnd::rnd(r), name_reason: Rnd::rnd(r) } } }
impl Rnd for FuelDemandGroup { fn rnd(r: &mut Random) -> Self { Self { reference: Rnd::rnd(r), country: Rnd::rnd(r), parent: Rnd::rnd(r), army_group: Rnd::rnd(r), name: Rnd::rnd(r), name_reason: Rnd::rnd(r), members: Rnd::rnd(r), children: Rnd::rnd(r) } } }
impl Rnd for DivisionEquipmentDeletionRow { fn rnd(r: &mut Random) -> Self { Self { division_handle: Rnd::rnd(r), country: Rnd::rnd(r), expeditionary_owner: Rnd::rnd(r), disposition: Rnd::rnd(r), cause: Rnd::rnd(r) } } }
impl Rnd for DivisionDeletionDisposition { fn rnd(r: &mut Random) -> Self { match r.next() % 6 { 0 => Self::Loss, 1 => Self::Returned, 2 => Self::Merged, 3 => Self::HqTransferred, 4 => Self::VolunteerTransferred, _ => Self::ExileTransferred } } }
impl Rnd for VariantChangeRow { fn rnd(r: &mut Random) -> Self { Self { sequence: Rnd::rnd(r), hour: Rnd::rnd(r), variant: Rnd::rnd(r), flags: Rnd::rnd(r), scalar: Rnd::rnd(r), sources: Rnd::rnd(r), organisation: Rnd::rnd(r), removed: Rnd::rnd(r), snapshot: Rnd::rnd(r), failure: Rnd::rnd(r) } } }
impl Rnd for VariantSnapshot { fn rnd(r: &mut Random) -> Self { Self { definition: Rnd::rnd(r), modules: Rnd::rnd(r), stats: Rnd::rnd(r), upgrades: Rnd::rnd(r) } } }
impl Rnd for VariantSnapshotUpgrade { fn rnd(r: &mut Random) -> Self { Self { ordinal: Rnd::rnd(r), definition_token: Rnd::rnd(r), level: Rnd::rnd(r) } } }
impl Rnd for VariantSnapshotModule { fn rnd(r: &mut Random) -> Self { Self { ordinal: Rnd::rnd(r), slot: Rnd::rnd(r), definition_token: Rnd::rnd(r), active: Rnd::rnd(r) } } }
impl Rnd for VariantSnapshotDefinition { fn rnd(r: &mut Random) -> Self { Self { id: Rnd::rnd(r), equipment_token: Rnd::rnd(r), creator_link: Rnd::rnd(r), origin_link: Rnd::rnd(r), append_variant_name: Rnd::rnd(r), obsolete: Rnd::rnd(r), classifier_flags: Rnd::rnd(r), mission_mask: Rnd::rnd(r), display_name: Rnd::rnd(r), variant_name: Rnd::rnd(r), explicit_entity: Rnd::rnd(r), archetype_token: Rnd::rnd(r), icon_active: Rnd::rnd(r), icon_kind: Rnd::rnd(r), icon: Rnd::rnd(r), version: Rnd::rnd(r), design: Rnd::rnd(r) } } }
impl Rnd for game_values::equipment::VariantMissionStats { fn rnd(r: &mut Random) -> Self { Self { mask: Rnd::rnd(r), stats: Rnd::rnd(r) } } }
impl Rnd for game_values::equipment::VariantModuleMissionExclusion { fn rnd(r: &mut Random) -> Self { Self { module_token: Rnd::rnd(r), mask: Rnd::rnd(r) } } }
impl Rnd for VariantOrganisationChange { fn rnd(r: &mut Random) -> Self { Self { organisation: Rnd::rnd(r), live: Rnd::rnd(r) } } }
impl Rnd for VariantSourceReferences { fn rnd(r: &mut Random) -> Self { Self { direct: Rnd::rnd(r), named: Rnd::rnd(r) } } }
impl Rnd for VariantScalarChange { fn rnd(r: &mut Random) -> Self { Self { obsolete: Rnd::rnd(r), auto_upgraded: Rnd::rnd(r), highlight: Rnd::rnd(r), max_version: Rnd::rnd(r), role_icon_index: Rnd::rnd(r), display_name: Rnd::rnd(r), model: Rnd::rnd(r), icon: Rnd::rnd(r), names_group: Rnd::rnd(r), niches: Rnd::rnd(r) } } }
impl Rnd for VariantIconChange { fn rnd(r: &mut Random) -> Self { Self { active: Rnd::rnd(r), kind: Rnd::rnd(r), text: Rnd::rnd(r) } } }
impl Rnd for DesignOrganisationLivenessRow { fn rnd(r: &mut Random) -> Self { Self { organisation: Rnd::rnd(r), live: Rnd::rnd(r) } } }
impl Rnd for DesignCountryTemplatesRow { fn rnd(r: &mut Random) -> Self { Self { country: Rnd::rnd(r), uses: Rnd::rnd(r), factors: Rnd::rnd(r), equipment: Rnd::rnd(r), failure: Rnd::rnd(r) } } }
impl Rnd for DesignCountryModifierRow { fn rnd(r: &mut Random) -> Self { Self { country: Rnd::rnd(r), modifier: Rnd::rnd(r), value: Rnd::rnd(r), failure: Rnd::rnd(r) } } }
impl Rnd for CountryFuelRow { fn rnd(r: &mut Random) -> Self { Self { country: Rnd::rnd(r), current_raw: Rnd::rnd(r), maximum_raw: Rnd::rnd(r), gain_raw: Rnd::rnd(r), cost_raw: Rnd::rnd(r), gain_from_states_raw: Rnd::rnd(r), lend_lease_gain_raw: Rnd::rnd(r), lend_lease_consumption_raw: Rnd::rnd(r), gain_per_oil_raw: Rnd::rnd(r), history_index: Rnd::rnd(r), remaining_hours: Rnd::rnd(r), ring_gain_raw: Rnd::rnd(r), ring_consumed_raw: Rnd::rnd(r), ring_other_raw: Rnd::rnd(r), ring_requested_0_raw: Rnd::rnd(r), ring_requested_1_raw: Rnd::rnd(r), ring_requested_2_raw: Rnd::rnd(r), ring_received_0_raw: Rnd::rnd(r), ring_received_1_raw: Rnd::rnd(r), ring_received_2_raw: Rnd::rnd(r), country_instance: Rnd::rnd(r), awards: Rnd::rnd(r), demand: Rnd::rnd(r), award_day: Rnd::rnd(r) } } }
impl Rnd for FuelAwardDay { fn rnd(r: &mut Random) -> Self { Self { country_instance: Rnd::rnd(r), continuity_start_hour: Rnd::rnd(r), last_hour: Rnd::rnd(r), gains_raw: Rnd::rnd(r), own_gain_raw: Rnd::rnd(r), own_gain_quantity_raw: Rnd::rnd(r), transfers_raw: Rnd::rnd(r), consumed_raw: Rnd::rnd(r), received_raw: Rnd::rnd(r), recipients: Rnd::rnd(r), reason: Rnd::rnd(r) } } }
impl Rnd for FuelAwardDayRecipient { fn rnd(r: &mut Random) -> Self { Self { kind: Rnd::rnd(r), reference: Rnd::rnd(r), owner: Rnd::rnd(r), host: Rnd::rnd(r), name: Rnd::rnd(r), name_reason: Rnd::rnd(r), first_hour: Rnd::rnd(r), last_hour: Rnd::rnd(r), amount_raw: Rnd::rnd(r) } } }
impl Rnd for FuelDemandRead { fn rnd(r: &mut Random) -> Self { Self { hour: Rnd::rnd(r), country_instance: Rnd::rnd(r), divisions: Rnd::rnd(r), army_reason: Rnd::rnd(r), groups: Rnd::rnd(r), group_reason: Rnd::rnd(r), fleets: Rnd::rnd(r), task_forces: Rnd::rnd(r), navy_reason: Rnd::rnd(r), sites: Rnd::rnd(r), air_reason: Rnd::rnd(r), contexts: Rnd::rnd(r), reason: Rnd::rnd(r) } } }
impl Rnd for FuelAwardRecipientRow { fn rnd(r: &mut Random) -> Self { Self { country: Rnd::rnd(r), kind: Rnd::rnd(r), reference: Rnd::rnd(r), occurrence: Rnd::rnd(r), position: Rnd::rnd(r), owner: Rnd::rnd(r), host: Rnd::rnd(r), name_present: Rnd::rnd(r), name: Rnd::rnd(r), name_reason: Rnd::rnd(r), first_offset: Rnd::rnd(r), last_offset: Rnd::rnd(r), amount_raw: Rnd::rnd(r) } } }
impl Rnd for VariantDefinitionRow { fn rnd(r: &mut Random) -> Self { Self { id: Rnd::rnd(r), equipment_token: Rnd::rnd(r), creator_link: Rnd::rnd(r), origin_link: Rnd::rnd(r), append_variant_name: Rnd::rnd(r), obsolete: Rnd::rnd(r), classifier_flags: Rnd::rnd(r), mission_mask: Rnd::rnd(r), display_name: Rnd::rnd(r), variant_name: Rnd::rnd(r), explicit_entity: Rnd::rnd(r), archetype_token: Rnd::rnd(r), icon_active: Rnd::rnd(r), icon_kind: Rnd::rnd(r), icon: Rnd::rnd(r), version: Rnd::rnd(r), design: Rnd::rnd(r) } } }
impl Rnd for ConstructionLineOutputRow { fn rnd(r: &mut Random) -> Self { Self { line: Rnd::rnd(r), railway: Rnd::rnd(r), construction_raw: Rnd::rnd(r), repair_raw: Rnd::rnd(r), bank_raw: Rnd::rnd(r), instant_raw: Rnd::rnd(r), carry_raw: Rnd::rnd(r), ticks: Rnd::rnd(r), repair_ticks: Rnd::rnd(r), since_hour: Rnd::rnd(r), observed_since_creation: Rnd::rnd(r), linked: Rnd::rnd(r), ended: Rnd::rnd(r), exact: Rnd::rnd(r), completion: Rnd::rnd(r), count_reset: Rnd::rnd(r), country: Rnd::rnd(r), building_type: Rnd::rnd(r), target_flags: Rnd::rnd(r), target_location: Rnd::rnd(r), target_state: Rnd::rnd(r), target_country: Rnd::rnd(r), route_first: Rnd::rnd(r), route_last: Rnd::rnd(r), built_levels: Rnd::rnd(r), repaired_levels: Rnd::rnd(r) } } }
impl Rnd for ConstructionCompletion { fn rnd(r: &mut Random) -> Self { Self { hour: Rnd::rnd(r), cancelled: Rnd::rnd(r) } } }
impl Rnd for RocketProductionOutputRow { fn rnd(r: &mut Random) -> Self { Self { country: Rnd::rnd(r), variant: Rnd::rnd(r), spent_raw: Rnd::rnd(r), instant_raw: Rnd::rnd(r), since_hour: Rnd::rnd(r), exact: Rnd::rnd(r), ticks: Rnd::rnd(r), inexact_ticks: Rnd::rnd(r), unknown_design_ticks: Rnd::rnd(r), unknown_country_ticks: Rnd::rnd(r), units: Rnd::rnd(r), units_exact: Rnd::rnd(r), deliveries: Rnd::rnd(r), inexact_deliveries: Rnd::rnd(r) } } }
impl Rnd for CombatLogObserverRow { fn rnd(r: &mut Random) -> Self { Self { combat: Rnd::rnd(r), attacker: Rnd::rnd(r), ordinal: Rnd::rnd(r), kind: Rnd::rnd(r), item: Rnd::rnd(r), index: Rnd::rnd(r), identity: Rnd::rnd(r), identity_2: Rnd::rnd(r), identity_3: Rnd::rnd(r), a: Rnd::rnd(r), b: Rnd::rnd(r), c: Rnd::rnd(r), d: Rnd::rnd(r), e: Rnd::rnd(r) } } }
impl Rnd for CombatLogBattleCountryRow { fn rnd(r: &mut Random) -> Self { Self { battle: Rnd::rnd(r), side: Rnd::rnd(r), ordinal: Rnd::rnd(r), country: Rnd::rnd(r) } } }
impl Rnd for CombatLogBattleModifierRow { fn rnd(r: &mut Random) -> Self { Self { battle: Rnd::rnd(r), side: Rnd::rnd(r), ordinal: Rnd::rnd(r), modifier: Rnd::rnd(r), hours: Rnd::rnd(r) } } }
impl Rnd for CombatLogBattleEquipmentRow { fn rnd(r: &mut Random) -> Self { Self { battle: Rnd::rnd(r), side: Rnd::rnd(r), kind: Rnd::rnd(r), ordinal: Rnd::rnd(r), variant: Rnd::rnd(r), amount_raw: Rnd::rnd(r) } } }
impl Rnd for CombatLogBattleSideRow { fn rnd(r: &mut Random) -> Self { Self { battle: Rnd::rnd(r), side: Rnd::rnd(r), manpower: Rnd::rnd(r), air_factor_raw: Rnd::rnd(r), leader: Rnd::rnd(r), pool_flags: Rnd::rnd(r) } } }
impl Rnd for CombatLogEnemyEquipmentRow { fn rnd(r: &mut Random) -> Self { Self { country: Rnd::rnd(r), group: Rnd::rnd(r), month: Rnd::rnd(r), ordinal: Rnd::rnd(r), variant: Rnd::rnd(r), amount_raw: Rnd::rnd(r) } } }
impl Rnd for CombatLogBattleRow { fn rnd(r: &mut Random) -> Self { Self { id: Rnd::rnd(r), reference_count: Rnd::rnd(r), date: Rnd::rnd(r), province: Rnd::rnd(r), flags: Rnd::rnd(r) } } }
impl Rnd for CombatLogReferenceRow { fn rnd(r: &mut Random) -> Self { Self { country: Rnd::rnd(r), group: Rnd::rnd(r), ordinal: Rnd::rnd(r), battle: Rnd::rnd(r), attacker: Rnd::rnd(r) } } }
impl Rnd for CombatLogTemplateRow { fn rnd(r: &mut Random) -> Self { Self { country: Rnd::rnd(r), group: Rnd::rnd(r), ordinal: Rnd::rnd(r), template: Rnd::rnd(r), date: Rnd::rnd(r), wins: Rnd::rnd(r), total: Rnd::rnd(r) } } }
impl Rnd for CombatLogManpowerRow { fn rnd(r: &mut Random) -> Self { Self { country: Rnd::rnd(r), group: Rnd::rnd(r), ordinal: Rnd::rnd(r), reason: Rnd::rnd(r), date: Rnd::rnd(r), losses_0: Rnd::rnd(r), losses_1: Rnd::rnd(r), losses_2: Rnd::rnd(r) } } }
impl Rnd for CombatLogMonthRow { fn rnd(r: &mut Random) -> Self { Self { country: Rnd::rnd(r), group: Rnd::rnd(r), kind: Rnd::rnd(r), ordinal: Rnd::rnd(r), reason: Rnd::rnd(r), date: Rnd::rnd(r), allow_zero: Rnd::rnd(r) } } }
impl Rnd for CombatLogGroupRow { fn rnd(r: &mut Random) -> Self { Self { country: Rnd::rnd(r), group: Rnd::rnd(r), ordinal: Rnd::rnd(r) } } }
impl Rnd for AirWingRow { fn rnd(r: &mut Random) -> Self { Self { id: Rnd::rnd(r), owner: Rnd::rnd(r), air_base: Rnd::rnd(r), base_override: Rnd::rnd(r), country_override: Rnd::rnd(r), planes: Rnd::rnd(r), acquired_manpower: Rnd::rnd(r), exile_country: Rnd::rnd(r), mission_mask: Rnd::rnd(r), mission_region: Rnd::rnd(r), base_range_raw: Rnd::rnd(r), ace: Rnd::rnd(r), mission_active: Rnd::rnd(r), eligibility_veto: Rnd::rnd(r), eligibility_counter: Rnd::rnd(r), eligibility_limit: Rnd::rnd(r), attached_orders_group: Rnd::rnd(r), pool_ordinal: Rnd::rnd(r), name: Rnd::rnd(r), pool_subunit: Rnd::rnd(r), raid_reference: Rnd::rnd(r), strategic_bombing_raw: Rnd::rnd(r), replacement_setting: Rnd::rnd(r), map_flags: Rnd::rnd(r), fuel_base_raw: Rnd::rnd(r), fuel_current_type: Rnd::rnd(r), fuel_effective_aircraft: Rnd::rnd(r), fuel_context_mode: Rnd::rnd(r), fuel_capacity_class: Rnd::rnd(r), fuel_override_resolved: Rnd::rnd(r) } } }
impl Rnd for AirWingRaidReference { fn rnd(r: &mut Random) -> Self { Self { raw: Rnd::rnd(r), resolves: Rnd::rnd(r) } } }
impl Rnd for BuildingBombingDamageRow { fn rnd(r: &mut Random) -> Self { Self { id: Rnd::rnd(r), game_hour: Rnd::rnd(r), attacker: Rnd::rnd(r), victim: Rnd::rnd(r), state: Rnd::rnd(r), province: Rnd::rnd(r), building_type: Rnd::rnd(r), native_cause: Rnd::rnd(r), cause: Rnd::rnd(r), amount_raw: Rnd::rnd(r), credited_raw: Rnd::rnd(r) } } }
impl Rnd for BuildingBombingDamageCause { fn rnd(r: &mut Random) -> Self { match r.next() % 8 { 0 => Self::Unknown, 1 => Self::AirMission, 2 => Self::AirNaval, 3 => Self::LandCombat, 4 => Self::Scripted, 5 => Self::Weekly, 6 => Self::ProgramTeardown, _ => Self::AbortDismantle } } }
impl Rnd for AirDailyRosterRow { fn rnd(r: &mut Random) -> Self { Self { country: Rnd::rnd(r), eligible: Rnd::rnd(r) } } }
impl Rnd for AirLossEventRow { fn rnd(r: &mut Random) -> Self { Self { id: Rnd::rnd(r), game_hour: Rnd::rnd(r), country: Rnd::rnd(r), region: Rnd::rnd(r), native_cause: Rnd::rnd(r), family_base: Rnd::rnd(r), credited_enemy: Rnd::rnd(r), amount_raw: Rnd::rnd(r), opponent: Rnd::rnd(r), daily_slot: Rnd::rnd(r) } } }
impl Rnd for AirBaseRegistrationRow { fn rnd(r: &mut Random) -> Self { Self { base: Rnd::rnd(r), slot: Rnd::rnd(r), capacity_raw: Rnd::rnd(r), wings: Rnd::rnd(r), carrier: Rnd::rnd(r), transport_planes: Rnd::rnd(r), fuel_demand_raw: Rnd::rnd(r), fuel_allocated_raw: Rnd::rnd(r) } } }
impl Rnd for AirBaseRegistrationCarrierInputs { fn rnd(r: &mut Random) -> Self { Self { country: Rnd::rnd(r), fuel_demand_raw: Rnd::rnd(r), fuel_allocated_raw: Rnd::rnd(r), pools: Rnd::rnd(r) } } }
impl Rnd for CarrierAirPool { fn rnd(r: &mut Random) -> Self { Self { type_index: Rnd::rnd(r), subunit_index: Rnd::rnd(r), wing_start: Rnd::rnd(r), wing_count: Rnd::rnd(r), current_fuel_raw: Rnd::rnd(r), maximum_fuel_raw: Rnd::rnd(r) } } }
impl Rnd for AirTheatreMemberRow { fn rnd(r: &mut Random) -> Self { Self { wing: Rnd::rnd(r), group: Rnd::rnd(r), ordinal: Rnd::rnd(r) } } }
impl Rnd for AirTheatreGroupRow { fn rnd(r: &mut Random) -> Self { Self { id: Rnd::rnd(r), theatre: Rnd::rnd(r), ordinal: Rnd::rnd(r), name: Rnd::rnd(r) } } }
impl Rnd for AirTheatreRow { fn rnd(r: &mut Random) -> Self { Self { id: Rnd::rnd(r), owner: Rnd::rnd(r), ordinal: Rnd::rnd(r), name: Rnd::rnd(r) } } }
impl Rnd for AirStatisticsRow { fn rnd(r: &mut Random) -> Self { Self { country: Rnd::rnd(r), region: Rnd::rnd(r), year_slot: Rnd::rnd(r), year_window_wrapped: Rnd::rnd(r), channels: Rnd::rnd(r) } } }
impl Rnd for AirAceRow { fn rnd(r: &mut Random) -> Self { Self { id: Rnd::rnd(r), country: Rnd::rnd(r), ordinal: Rnd::rnd(r), aircraft_type_mask: Rnd::rnd(r), assigned_wing: Rnd::rnd(r), alive: Rnd::rnd(r), handled: Rnd::rnd(r), kill_type: Rnd::rnd(r), death: Rnd::rnd(r), name: Rnd::rnd(r), surname: Rnd::rnd(r), callsign: Rnd::rnd(r), presentation: Rnd::rnd(r) } } }
impl Rnd for AirAcePresentation { fn rnd(r: &mut Random) -> Self { Self { gender: Rnd::rnd(r), pool_index: Rnd::rnd(r), definition: Rnd::rnd(r), portrait: Rnd::rnd(r) } } }
impl Rnd for AirAcePortraitInputs { fn rnd(r: &mut Random) -> Self { Self { cached: Rnd::rnd(r), culture: Rnd::rnd(r), fallback: Rnd::rnd(r) } } }
impl Rnd for AceDeath { fn rnd(r: &mut Random) -> Self { Self { killer_ace: Rnd::rnd(r), killer_country: Rnd::rnd(r) } } }
impl Rnd for AirRegionCombatRow { fn rnd(r: &mut Random) -> Self { Self { country: Rnd::rnd(r), region: Rnd::rnd(r), owner: Rnd::rnd(r), own: Rnd::rnd(r), foreign: Rnd::rnd(r) } } }
impl Rnd for AirCombatRecord { fn rnd(r: &mut Random) -> Self { Self { wing_id: Rnd::rnd(r), date: Rnd::rnd(r), planes: Rnd::rnd(r), mission_mask: Rnd::rnd(r), selection: Rnd::rnd(r), classification: Rnd::rnd(r), copied: Rnd::rnd(r), attributed_country: Rnd::rnd(r), first_damage: Rnd::rnd(r), second_damage: Rnd::rnd(r), equipment: Rnd::rnd(r) } } }
impl Rnd for AirCombatEquipment { fn rnd(r: &mut Random) -> Self { Self { variant: Rnd::rnd(r), amount_raw: Rnd::rnd(r) } } }
impl Rnd for AirCombatDamage { fn rnd(r: &mut Random) -> Self { Self { cause: Rnd::rnd(r), amount: Rnd::rnd(r) } } }
impl Rnd for AirRegionDamageRow { fn rnd(r: &mut Random) -> Self { Self { country: Rnd::rnd(r), region: Rnd::rnd(r), entries: Rnd::rnd(r) } } }
impl Rnd for AirDamageEntry { fn rnd(r: &mut Random) -> Self { Self { side: Rnd::rnd(r), date: Rnd::rnd(r), wing_id: Rnd::rnd(r), classification: Rnd::rnd(r), channel: Rnd::rnd(r), cause: Rnd::rnd(r), amount: Rnd::rnd(r) } } }
impl Rnd for AirRegionHistoryRow { fn rnd(r: &mut Random) -> Self { Self { country: Rnd::rnd(r), region: Rnd::rnd(r), entries: Rnd::rnd(r) } } }
impl Rnd for AirHistoryEntry { fn rnd(r: &mut Random) -> Self { Self { side: Rnd::rnd(r), date: Rnd::rnd(r), wing_id: Rnd::rnd(r), classification: Rnd::rnd(r), region_owner: Rnd::rnd(r), planes: Rnd::rnd(r), mission_mask: Rnd::rnd(r), selection: Rnd::rnd(r), copied: Rnd::rnd(r), attributed_country: Rnd::rnd(r) } } }
impl Rnd for WingCumulativeRow { fn rnd(r: &mut Random) -> Self { Self { id: Rnd::rnd(r), accidents: Rnd::rnd(r), experience: Rnd::rnd(r) } } }
impl Rnd for AirBaseRow { fn rnd(r: &mut Random) -> Self { Self { id: Rnd::rnd(r), state: Rnd::rnd(r), province: Rnd::rnd(r), host: Rnd::rnd(r), capacity: Rnd::rnd(r), kind: Rnd::rnd(r), carrier: Rnd::rnd(r) } } }
impl Rnd for AirBaseCarrierInputs { fn rnd(r: &mut Random) -> Self { Self { registered_countries: Rnd::rnd(r), host_name: Rnd::rnd(r) } } }
impl Rnd for AirBaseCountryOccurrence { fn rnd(r: &mut Random) -> Self { Self { country: Rnd::rnd(r), slot: Rnd::rnd(r) } } }
impl Rnd for WingEquipmentRow { fn rnd(r: &mut Random) -> Self { Self { wing: Rnd::rnd(r), ordinal: Rnd::rnd(r), variant: Rnd::rnd(r), amount_raw: Rnd::rnd(r) } } }
impl Rnd for AirNavalPatrolHistoryRow { fn rnd(r: &mut Random) -> Self { Self { country: Rnd::rnd(r), region: Rnd::rnd(r), level: Rnd::rnd(r), index: Rnd::rnd(r), enemy_ships_sunk_raw: Rnd::rnd(r), our_fighters_lost_raw: Rnd::rnd(r), scenario_channels: Rnd::rnd(r), menu: Rnd::rnd(r), window: Rnd::rnd(r) } } }
impl Rnd for AirHistoryWindow { fn rnd(r: &mut Random) -> Self { Self { complete: Rnd::rnd(r), capacity: Rnd::rnd(r), current: Rnd::rnd(r), wrapped: Rnd::rnd(r) } } }
impl Rnd for AirNavalPatrolCombatRow { fn rnd(r: &mut Random) -> Self { Self { country: Rnd::rnd(r), ordinal: Rnd::rnd(r), province: Rnd::rnd(r), region: Rnd::rnd(r) } } }
impl Rnd for AirSortieModifierMetadataRow { fn rnd(r: &mut Random) -> Self { Self { flags: Rnd::rnd(r), feature_selector: Rnd::rnd(r), callback_kind: Rnd::rnd(r) } } }
impl Rnd for AirSortieSpecialBaseRow { fn rnd(r: &mut Random) -> Self { Self { base: Rnd::rnd(r), rocket_slots: Rnd::rnd(r), carrier_stance: Rnd::rnd(r), leader_modifier_raw: Rnd::rnd(r), task_force_combats: Rnd::rnd(r), task_force_region: Rnd::rnd(r) } } }
impl Rnd for AirSortieModifierRow { fn rnd(r: &mut Random) -> Self { Self { scope: Rnd::rnd(r), subject: Rnd::rnd(r), region: Rnd::rnd(r), raw: Rnd::rnd(r) } } }
impl Rnd for AirSortieBaseCountryRow { fn rnd(r: &mut Random) -> Self { Self { base: Rnd::rnd(r), country: Rnd::rnd(r), capacity_raw: Rnd::rnd(r), supply_raw: Rnd::rnd(r), fuel_demand_raw: Rnd::rnd(r), fuel_allocated_raw: Rnd::rnd(r) } } }
impl Rnd for AirMissionInputRow { fn rnd(r: &mut Random) -> Self { Self { wing: Rnd::rnd(r), coverage_raw: Rnd::rnd(r), reassignment_penalty_raw: Rnd::rnd(r), last_target_province: Rnd::rnd(r), reached_count: Rnd::rnd(r), reached_provinces: Rnd::rnd(r), definition_map_flags: Rnd::rnd(r), cas_ratio_raw: Rnd::rnd(r), interception_alert_gate: Rnd::rnd(r), current_type: Rnd::rnd(r), effective_aircraft: Rnd::rnd(r), normalization: Rnd::rnd(r), detection_stat_13: Rnd::rnd(r), detection_stat_14: Rnd::rnd(r), patrol_disruption_raw: Rnd::rnd(r), patrol_attack_raw: Rnd::rnd(r), patrol_defence_raw: Rnd::rnd(r), patrol_speed_raw: Rnd::rnd(r), patrol_wing_attack_raw: Rnd::rnd(r), patrol_wing_defence_raw: Rnd::rnd(r), patrol_night_applied_raw: Rnd::rnd(r) } } }
impl Rnd for AirMissionNormalization { fn rnd(r: &mut Random) -> Self { Self { night_stat: Rnd::rnd(r), modifiers: Rnd::rnd(r) } } }
impl Rnd for AirNormalizationEntry { fn rnd(r: &mut Random) -> Self { Self { present: Rnd::rnd(r), raw: Rnd::rnd(r) } } }
impl Rnd for AirReferenceWitnessRow { fn rnd(r: &mut Random) -> Self { Self { handle: Rnd::rnd(r), base_kind: Rnd::rnd(r), state: Rnd::rnd(r), province: Rnd::rnd(r), host: Rnd::rnd(r), host_owner: Rnd::rnd(r), host_without_task_force: Rnd::rnd(r) } } }
impl Rnd for AirCountryRelationRow { fn rnd(r: &mut Random) -> Self { Self { country: Rnd::rnd(r), kind: Rnd::rnd(r), ordinal: Rnd::rnd(r), other: Rnd::rnd(r) } } }
impl Rnd for AirRegionalMissionRow { fn rnd(r: &mut Random) -> Self { Self { wing: Rnd::rnd(r), ordinal: Rnd::rnd(r), active_order: Rnd::rnd(r) } } }
impl Rnd for AirGroundCrewRow { fn rnd(r: &mut Random) -> Self { Self { supply: Rnd::rnd(r), country: Rnd::rnd(r), region: Rnd::rnd(r), enabled: Rnd::rnd(r), supply_severity: Rnd::rnd(r), supply_needed: Rnd::rnd(r), supply_supplied: Rnd::rnd(r), supply_deficit_extra: Rnd::rnd(r) } } }
impl Rnd for AirSupplySummary { fn rnd(r: &mut Random) -> Self { Self { severity: Rnd::rnd(r), needed: Rnd::rnd(r), supplied: Rnd::rnd(r), deficit: Rnd::rnd(r) } } }
impl Rnd for AirTransferInputRow { fn rnd(r: &mut Random) -> Self { Self { wing: Rnd::rnd(r), base: Rnd::rnd(r), ordinal: Rnd::rnd(r), progress_raw: Rnd::rnd(r), distance_raw: Rnd::rnd(r) } } }
impl Fix for AceRangeInputRow {}
impl Fix for ActiveAbilityRow {}
impl Fix for ActiveIdeaRow {}
impl Fix for AdvisorRoleRow {}
impl Fix for AdvisorTokenRow {}
impl Fix for AgencyOperationBuffersRow {}
impl Fix for AgencyUpgradeLevelRow {}
impl Fix for AirAceRow {}
impl Fix for AirBaseRegistrationRow {}
impl Fix for AirBaseRow {}
impl Fix for AirCountryRelationRow {}
impl Fix for AirDailyRosterRow {}
impl Fix for AirGroundCrewRow {}
impl Fix for AirMissionInputRow {}
impl Fix for AirNavalPatrolCombatRow {}
impl Fix for AirNavalPatrolHistoryRow {}
impl Fix for AirReferenceWitnessRow {}
impl Fix for AirRegionCombatRow {}
impl Fix for AirRegionDamageRow {}
impl Fix for AirRegionHistoryRow {}
impl Fix for AirRegionalMissionRow {}
impl Fix for AirSortieBaseCountryRow {}
impl Fix for AirSortieModifierMetadataRow {}
impl Fix for AirSortieModifierRow {}
impl Fix for AirSortieSpecialBaseRow {}
impl Fix for AirStatisticsRow {}
impl Fix for AirTheatreGroupRow {}
impl Fix for AirTheatreMemberRow {}
impl Fix for AirTheatreRow {}
impl Fix for AirTransferInputRow {}
impl Fix for AirWingRow {}
impl Fix for ArmyGroupMemberRow {}
impl Fix for ArmyIconInputRow {}
impl Fix for ArmyOrderRow {}
impl Fix for ArmyUpgradeDeliveryRow {}
impl Fix for ArmyUpgradeGroupRow {}
impl Fix for ArmyUpgradeProducedRow {}
impl Fix for ArmyUpgradeRequestRow {}
impl Fix for AttritionModifierBreakdownRow {}
impl Fix for AutonomyRow {}
impl Fix for AvailableAdvisorRow {}
impl Fix for AvailableEquipmentVariantRow {}
impl Fix for BattleSoundRow {}
impl Fix for BorderConflictRow {}
impl Fix for BuildingBombingDamageRow {}
impl Fix for BuildingConstructionRow {}
impl Fix for BuildingRow {}
impl Fix for CampaignRow {}
impl Fix for CapitulationRow {}
impl Fix for CapturedOperativeReferenceRow {}
impl Fix for CharacterOperativeRow {}
impl Fix for CharacterPortraitRow {}
impl Fix for CharacterRow {}
impl Fix for ClockRow {}
impl Fix for CombatEngagementRefreshRow {}
impl Fix for CombatLogBattleCountryRow {}
impl Fix for CombatLogBattleEquipmentRow {}
impl Fix for CombatLogBattleModifierRow {}
impl Fix for CombatLogBattleRow {}
impl Fix for CombatLogBattleSideRow {}
impl Fix for CombatLogEnemyEquipmentRow {}
impl Fix for CombatLogEquipmentRow {}
impl Fix for CombatLogGroupRow {}
impl Fix for CombatLogManpowerRow {}
impl Fix for CombatLogMonthRow {}
impl Fix for CombatLogObserverRow {}
impl Fix for CombatLogReferenceRow {}
impl Fix for CombatLogStateRow {}
impl Fix for CombatLogTemplateRow {}
impl Fix for CompletedFocusRow {}
impl Fix for ConstructionLineOutputRow {}
impl Fix for ConvoyClientRow {}
impl Fix for CoreSupplyAccessRow {}
impl Fix for CountryAppearanceRow {}
impl Fix for CountryBuildingResourceRow {}
impl Fix for CountryCharacterRow {}
impl Fix for CountryCivilWarRow {}
impl Fix for CountryCollaborationRow {}
impl Fix for CountryCommandPowerRow {}
impl Fix for CountryCounterInputRow {}
impl Fix for CountryEquipmentModuleRow {}
impl Fix for CountryExperienceGainRow {}
impl Fix for CountryExperienceRow {}
impl Fix for CountryFactoriesRow {}
impl Fix for CountryFuelConsumerRow {}
impl Fix for CountryFuelRow {}
impl Fix for CountryIntelRow {}
impl Fix for CountryLeaderRoleRow {}
impl Fix for CountryLinkRow {}
impl Fix for CountryLocalSubunitRow {}
impl Fix for CountryMarketRow {}
impl Fix for CountryOccupationReserveManpowerRow {}
impl Fix for CountryOilFactorRow {}
impl Fix for CountryPowerChangeRow {}
impl Fix for CountryResourceRow {}
impl Fix for CountryRow {}
impl Fix for CountryStabilityLineRow {}
impl Fix for CountryTacticUnlockRow {}
impl Fix for CountryTemplateStateRow {}
impl Fix for CountryUnitBonusRow {}
impl Fix for CountryUnitSpeedEntryRow {}
impl Fix for CountryVisibilityRow {}
impl Fix for CountryWarRow {}
impl Fix for CountryWargoalRow {}
impl Fix for CryptologyRow {}
impl Fix for DecisionCountsRow {}
impl Fix for DecisionRandomItemRow {}
impl Fix for DecisionRow {}
impl Fix for DeploymentConveyorRow {}
impl Fix for DeploymentEquipmentRow {}
impl Fix for DeploymentLineRow {}
impl Fix for DeploymentManpowerRow {}
impl Fix for DesignCountryModifierRow {}
impl Fix for DesignCountryTemplatesRow {}
impl Fix for DesignObserverContextRow {}
impl Fix for DesignOrganisationLivenessRow {}
impl Fix for DestroyedDivisionsRow {}
impl Fix for DisruptedSupplyRow {}
impl Fix for DivisionCensusRow {}
impl Fix for DivisionEquipmentRow {}
impl Fix for DivisionHistoryRow {}
impl Fix for DivisionLandInputsRow {}
impl Fix for DivisionModelInputRow {}
impl Fix for DivisionPanelSourceRow {}
impl Fix for DivisionPanelStatsRow {}
impl Fix for DivisionRetreatBanRow {}
impl Fix for DivisionRow {}
impl Fix for DivisionStatusRow {}
impl Fix for DivisionTemplateIconRow {}
impl Fix for DoctrineCostReductionRow {}
impl Fix for DoctrineCountryRow {}
impl Fix for DoctrineEquipmentBonusRow {}
impl Fix for DoctrineFolderRow {}
impl Fix for DoctrineLeaderMasteryRow {}
impl Fix for DoctrineMasteryGrantRow {}
impl Fix for DoctrineTrackRow {}
impl Fix for DynamicModifierRow {}
impl Fix for EquipmentAvailabilityRow {}
impl Fix for FacilityMapFlagRow {}
impl Fix for FactionAccountRow {}
impl Fix for FactionAdvisorModifierRow {}
impl Fix for FactionAdvisorRow {}
impl Fix for FactionDoctrineRow {}
impl Fix for FactionGoalEntryRow {}
impl Fix for FactionGoalStatusRow {}
impl Fix for FactionManpowerRow {}
impl Fix for FactionMemberRow {}
impl Fix for FactionMinimumUpgradeRow {}
impl Fix for FactionProgramRow {}
impl Fix for FactionProjectionRow {}
impl Fix for FactionResearchRow {}
impl Fix for FactionResourceRow {}
impl Fix for FactionRow {}
impl Fix for FactionRuleRow {}
impl Fix for FactionTheatreRow {}
impl Fix for FactionUnlockRow {}
impl Fix for FactionVariableRow {}
impl Fix for FleetCounterInputRow {}
impl Fix for FleetRow {}
impl Fix for FloatingHarborDeploymentRow {}
impl Fix for FocusRow {}
impl Fix for ForeignHomebaseRow {}
impl Fix for GlobalSavedEventTargetRow {}
impl Fix for GovernmentChangeRow {}
impl Fix for HiredAdvisorRow {}
impl Fix for HubMotorizationRow {}
impl Fix for HumanControllerRow {}
impl Fix for IncomingDiplomaticActionRow {}
impl Fix for IndustrialOrganisationDetailsRow {}
impl Fix for IndustrialOrganisationHistoryRow {}
impl Fix for IndustrialOrganisationPoliciesRow {}
impl Fix for IndustrialOrganisationRow {}
impl Fix for IntelContributionRow {}
impl Fix for IntelNetworkAuxiliaryRow {}
impl Fix for IntelNetworkRow {}
impl Fix for IntelNetworkSummaryRow {}
impl Fix for IntelSourceRow {}
impl Fix for IntelligenceAgencyRow {}
impl Fix for InvasionPreparationRow {}
impl Fix for LandCombatDetailsRow {}
impl Fix for LandCombatDivisionModifierRow {}
impl Fix for LandCombatDivisionRow {}
impl Fix for LandCombatEdgesRow {}
impl Fix for LandCombatModifierRow {}
impl Fix for LandCombatProgressRow {}
impl Fix for LandCombatResultsRow {}
impl Fix for LandCombatRow {}
impl Fix for LandCombatSideRow {}
impl Fix for LandDivisionDamageRow {}
impl Fix for LandEventCoverageRow {}
impl Fix for LandTheatreGroupRow {}
impl Fix for LandTheatreMemberRow {}
impl Fix for LandTheatreRow {}
impl Fix for LandUnitOrderRow {}
impl Fix for LeaderPortraitPathRow {}
impl Fix for LeaderPortraitRow {}
impl Fix for LendLeaseAgreementRow {}
impl Fix for LendLeaseEquipmentRow {}
impl Fix for LexicalTokenRow {}
impl Fix for LocalPlayerRow {}
impl Fix for LogisticsEquipmentRow {}
impl Fix for MarketContractTermsRow {}
impl Fix for MarketEventRow {}
impl Fix for ModifierDefinitionRow {}
impl Fix for MovementStateTermRow {}
impl Fix for NavalAccidentReportRow {}
impl Fix for NavalBaseRow {}
impl Fix for NavalCombatAirBaseWingHandlesRow {}
impl Fix for NavalCombatDetailsRow {}
impl Fix for NavalCombatParticipantRow {}
impl Fix for NavalCombatResultDetailsRow {}
impl Fix for NavalCombatRow {}
impl Fix for NavalCombatShipRow {}
impl Fix for NavalCombatTransferRow {}
impl Fix for NavalMineLevelRow {}
impl Fix for NavalMissionCommanderRow {}
impl Fix for NavalMissionCountryRow {}
impl Fix for NavalMissionLedgerRow {}
impl Fix for NavalMissionTaskForceRow {}
impl Fix for NavalModifierBreakdownRow {}
impl Fix for NavalPatrolMissionInputRow {}
impl Fix for NavalRefitProgressRow {}
impl Fix for NavalRefitShipRow {}
impl Fix for NavalRegionAccessRow {}
impl Fix for NavalRegionalMineRow {}
impl Fix for NavalRepairBaseRow {}
impl Fix for NavalRepairChildRow {}
impl Fix for NavalRepairCountryRow {}
impl Fix for NavalRepairFleetRow {}
impl Fix for NavalRepairQueueRow {}
impl Fix for NavalRepairTaskForceRow {}
impl Fix for NavalResultCountryRow {}
impl Fix for NavalResultMemberRow {}
impl Fix for NavalResultRow {}
impl Fix for NavalResultSourceRow {}
impl Fix for NavalSupremacyRow {}
impl Fix for NavalTaskForceCompositionRow {}
impl Fix for NavalTransferUnitRow {}
impl Fix for NukeRow {}
impl Fix for OccupationSettingsRow {}
impl Fix for OperationAssignmentRow {}
impl Fix for OperationRow {}
impl Fix for OperationTokensRow {}
impl Fix for OperativeMembershipRow {}
impl Fix for OperativeMissionRow {}
impl Fix for OrdersGroupCounterInputRow {}
impl Fix for OrdersGroupMemberRow {}
impl Fix for OrdersGroupPlanRow {}
impl Fix for OrdersGroupRow {}
impl Fix for OwnedWargoalRow {}
impl Fix for OwnerTransportSpeedRow {}
impl Fix for PartyLeaderRow {}
impl Fix for PeaceConferenceRow {}
impl Fix for PeaceSettlementRow {}
impl Fix for PlayerRow {}
impl Fix for PoliticalPartyRow {}
impl Fix for PoliticsCaptureCoverageRow {}
impl Fix for PoliticsRow {}
impl Fix for PowerBalanceMemberRow {}
impl Fix for PowerBalanceModifierBreakdownRow {}
impl Fix for PowerBalanceOverrideRow {}
impl Fix for PowerBalanceRangeRow {}
impl Fix for PowerBalanceRow {}
impl Fix for PreferredTacticRow {}
impl Fix for ProductionLicenseRecordRow {}
impl Fix for ProductionLicenseRow {}
impl Fix for ProductionLineConversionRow {}
impl Fix for ProductionLineModifiersRow {}
impl Fix for ProductionLineOutputRow {}
impl Fix for ProductionLineRow {}
impl Fix for ProjectBreakthroughRow {}
impl Fix for ProjectHistoryRow {}
impl Fix for ProjectProgramRow {}
impl Fix for ProjectRow {}
impl Fix for ProvinceNameRow {}
impl Fix for ProvinceRow {}
impl Fix for ProvinceSupplyRow {}
impl Fix for ProvinceUnitOrderRow {}
impl Fix for PurchaseContractRow {}
impl Fix for RadarCoverageRow {}
impl Fix for RaidAirScoreRow {}
impl Fix for RaidAirSiteRow {}
impl Fix for RaidCooldownRow {}
impl Fix for RaidCountryInputRow {}
impl Fix for RaidCountryRow {}
impl Fix for RaidEquipmentRow {}
impl Fix for RaidFacilityRow {}
impl Fix for RaidIntelInputRow {}
impl Fix for RaidPathDistanceRow {}
impl Fix for RaidPlayerAllowedTypeRow {}
impl Fix for RaidRow {}
impl Fix for RaidSpeedInputRow {}
impl Fix for RaidTargetRow {}
impl Fix for RaidTargetStatusRow {}
impl Fix for RaidTooltipOperandRow {}
impl Fix for RailCooldownRow {}
impl Fix for RailEdgeRow {}
impl Fix for RailwayConstructionRow {}
impl Fix for RegionalConvoyEfficiencyRow {}
impl Fix for RelationLinkRow {}
impl Fix for RelationOpinionRow {}
impl Fix for RelationTupleRow {}
impl Fix for ResearchAppliedBonusRow {}
impl Fix for ResearchInputRow {}
impl Fix for ResearchModifierRow {}
impl Fix for ResearchSlotRow {}
impl Fix for ResearchTechnologyRow {}
impl Fix for ReserveModifierBreakdownRow {}
impl Fix for ReserveModifierTreeRow {}
impl Fix for ReservedCountryNamingRow {}
impl Fix for ReservedNearestBaseRow {}
impl Fix for ReservedNearestNavyRow {}
impl Fix for ResourceDefinitionRow {}
impl Fix for ResourceExchangeRow {}
impl Fix for ResourceOriginRow {}
impl Fix for ResourceRightRow {}
impl Fix for RiverRelationRow {}
impl Fix for ScientistDailyRow {}
impl Fix for ScientistRow {}
impl Fix for ScientistSkillRow {}
impl Fix for ScriptFlagRow {}
impl Fix for ScriptVariableNameRow {}
impl Fix for ScriptVariableValueRow {}
impl Fix for ScriptVariablesRow {}
impl Fix for SentVolunteerRow {}
impl Fix for ShipModelRow {}
impl Fix for ShipRow {}
impl Fix for SimulationFeatureRow {}
impl Fix for SliceReadRow {}
impl Fix for StateAssignedManpowerRow {}
impl Fix for StateBaseResourceRow {}
impl Fix for StateBuildingInputRow {}
impl Fix for StateCoreRow {}
impl Fix for StateDynamicModifierRow {}
impl Fix for StateFlagRow {}
impl Fix for StateGarrisonRow {}
impl Fix for StateOccupationLawRow {}
impl Fix for StateResistanceRow {}
impl Fix for StateResourceInputRow {}
impl Fix for StateResourceRow {}
impl Fix for StateRow {}
impl Fix for StateTemporaryResourceRow {}
impl Fix for StateVisibilityRow {}
impl Fix for StationedUnitRow {}
impl Fix for StockpileArchetypeRow {}
impl Fix for StockpileRow {}
impl Fix for StrategicOperativeRow {}
impl Fix for StrategicRegionWeightRow {}
impl Fix for SubjectRow {}
impl Fix for SunkConvoyRow {}
impl Fix for SunkShipsRow {}
impl Fix for SupplyNodeRow {}
impl Fix for TaskForceCounterInputRow {}
impl Fix for TaskForceMapMotionRow {}
impl Fix for TaskForceMissionRow {}
impl Fix for TaskForceRow {}
impl Fix for TechSharingGroupRow {}
impl Fix for TechSharingMemberRow {}
impl Fix for TechnologyDefinitionRow {}
impl Fix for TemperatureContentRow {}
impl Fix for TheatreAreaRow {}
impl Fix for ThreatCountryAggregateRow {}
impl Fix for ThreatSourceRow {}
impl Fix for TimedIdeaRow {}
impl Fix for TradeRouteRow {}
impl Fix for TrainInventoryRow {}
impl Fix for TransportAirRegionRow {}
impl Fix for TransportAirRootRow {}
impl Fix for TransportLedgerRow {}
impl Fix for TransportNavyRow {}
impl Fix for TransportReceiverRow {}
impl Fix for TransportRiskShipsRow {}
impl Fix for TransportSearchRegionRow {}
impl Fix for TransportSpottingOwnerRow {}
impl Fix for TransportSpottingRegionRow {}
impl Fix for UnitIntelRow {}
impl Fix for UnitLeaderRow {}
impl Fix for UnitLeaderTraitExperienceRow {}
impl Fix for UnitLeaderTraitRow {}
impl Fix for VariantDefinitionRow {}
impl Fix for VariantModuleRow {}
impl Fix for VariantStatsRow {}
impl Fix for VariantUpgradeRow {}
impl Fix for VolunteerHostRow {}
impl Fix for WarCapturedProvinceRow {}
impl Fix for WarLendLeaseHistoryRow {}
impl Fix for WarNameRuleRow {}
impl Fix for WarOverviewCountryRow {}
impl Fix for WarOwnedRelationRow {}
impl Fix for WarParticipationRow {}
impl Fix for WarRelationGoalRow {}
impl Fix for WarRelationRow {}
impl Fix for WargoalJustificationRow {}
impl Fix for WargoalTargetRow {}
impl Fix for WeatherRegionRow {}
impl Fix for WingCumulativeRow {}
impl Fix for WingEquipmentRow {}
impl Fix for WorldTensionRow {}

fn tables(out: &mut Out) {
    out.table::<AirWingRow>("AirWings", 18);
    out.table::<WingEquipmentRow>("WingEquipment", 90);
    out.table::<AirBaseRow>("AirBases", 91);
    out.table::<WingCumulativeRow>("WingCumulative", 92);
    out.table::<AirRegionHistoryRow>("AirRegionHistory", 93);
    out.table::<AirRegionDamageRow>("AirRegionDamage", 94);
    out.table::<AirAceRow>("AirAces", 95);
    out.table::<AirStatisticsRow>("AirStatistics", 96);
    out.table::<AirTheatreRow>("AirTheatres", 103);
    out.table::<AirTheatreGroupRow>("AirTheatreGroups", 104);
    out.table::<AirTheatreMemberRow>("AirTheatreMembers", 105);
    out.table::<AirBaseRegistrationRow>("AirBaseRegistrations", 128);
    out.table::<AirRegionalMissionRow>("AirRegionalMissions", 225);
    out.table::<AirCountryRelationRow>("AirCountryRelations", 226);
    out.table::<AirReferenceWitnessRow>("AirReferenceWitnesses", 227);
    out.table::<AirMissionInputRow>("AirMissionInputs", 229);
    out.table::<AirSortieBaseCountryRow>("AirSortieBaseCountries", 230);
    out.table::<AirSortieModifierRow>("AirSortieModifiers", 231);
    out.table::<AirSortieSpecialBaseRow>("AirSortieSpecialBases", 232);
    out.table::<AirSortieModifierMetadataRow>("AirSortieModifierMetadata", 233);
    out.table::<AirNavalPatrolCombatRow>("AirNavalPatrolCombats", 235);
    out.table::<AirNavalPatrolHistoryRow>("AirNavalPatrolHistories", 236);
    out.table::<AirLossEventRow>("AirLossEvents", 303);
    out.table::<BuildingBombingDamageRow>("BuildingBombingDamage", 304);
    out.table::<AirDailyRosterRow>("AirDailyRoster", 305);
    out.table::<AirRegionCombatRow>("AirRegionCombat", 321);
    out.table::<AirGroundCrewRow>("AirGroundCrews", 414);
    out.table::<AirTransferInputRow>("AirTransferInputs", 415);
    out.table::<ProductionLineRow>("ProductionLines", 39);
    out.table::<StockpileRow>("Stockpiles", 40);
    out.table::<DivisionEquipmentRow>("DivisionEquipment", 41);
    out.table::<VariantDefinitionRow>("VariantDefinitions", 42);
    out.table::<VariantModuleRow>("VariantModules", 43);
    out.table::<VariantStatsRow>("VariantStats", 44);
    out.table::<VariantUpgradeRow>("VariantUpgrades", 45);
    out.table::<ArmyUpgradeGroupRow>("ArmyUpgradeGroups", 46);
    out.table::<ArmyUpgradeRequestRow>("ArmyUpgradeRequests", 47);
    out.table::<ArmyUpgradeDeliveryRow>("ArmyUpgradeDeliveries", 48);
    out.table::<ArmyUpgradeProducedRow>("ArmyUpgradeProduced", 49);
    out.table::<CountryFuelRow>("CountryFuel", 50);
    out.table::<ResourceDefinitionRow>("ResourceDefinitions", 51);
    out.table::<CountryResourceRow>("CountryResources", 52);
    out.table::<ResourceExchangeRow>("ResourceExchanges", 53);
    out.table::<PurchaseContractRow>("PurchaseContracts", 54);
    out.table::<BuildingRow>("StateBuildings", 60);
    out.table::<BuildingRow>("ProvinceBuildings", 61);
    out.table::<StateBaseResourceRow>("StateBaseResources", 62);
    out.table::<BuildingConstructionRow>("BuildingConstruction", 63);
    out.table::<RailwayConstructionRow>("RailwayConstruction", 64);
    out.table::<ProductionLicenseRow>("ProductionLicenses", 129);
    out.table::<DeploymentConveyorRow>("DeploymentConveyors", 130);
    out.table::<DeploymentLineRow>("DeploymentLines", 131);
    out.table::<DeploymentManpowerRow>("DeploymentManpower", 132);
    out.table::<DeploymentEquipmentRow>("DeploymentEquipment", 133);
    out.table::<ProductionLicenseRecordRow>("ProductionLicenseRecords", 137);
    out.table::<CountryLocalSubunitRow>("CountryLocalSubunits", 189);
    out.table::<AvailableEquipmentVariantRow>("AvailableEquipmentVariants", 190);
    out.table::<DivisionEquipmentRow>("NewDivisionEquipment", 191);
    out.table::<CountryFuelConsumerRow>("CountryFuelConsumers", 196);
    out.table::<StockpileArchetypeRow>("StockpileArchetypes", 202);
    out.table::<StateResourceInputRow>("StateResourceInputs", 205);
    out.table::<StateResourceRow>("StateResources", 206);
    out.table::<CountryBuildingResourceRow>("CountryBuildingResources", 208);
    out.table::<CountryFactoriesRow>("CountryFactories", 252);
    out.table::<LogisticsEquipmentRow>("LogisticsEquipment", 260);
    out.table::<IndustrialOrganisationRow>("IndustrialOrganisations", 261);
    out.table::<IndustrialOrganisationHistoryRow>("IndustrialOrganisationHistory", 262);
    out.table::<ProductionLineOutputRow>("ProductionLineOutput", 263);
    out.table::<ConstructionLineOutputRow>("ConstructionLineOutput", 264);
    out.table::<CombatLogEquipmentRow>("CombatLogEquipment", 265);
    out.table::<CombatLogStateRow>("CombatLogState", 266);
    out.table::<LendLeaseEquipmentRow>("LendLeaseEquipment", 267);
    out.table::<EquipmentDestructionRow>("EquipmentDestruction", 269);
    out.table::<CountryProductionModifiersRow>("CountryProductionModifiers", 278);
    out.table::<ProductionLineModifiersRow>("ProductionLineModifiers", 279);
    out.table::<DivisionEquipmentDeletionRow>("DivisionEquipmentDeletions", 297);
    out.table::<RocketProductionOutputRow>("RocketProductionOutput", 307);
    out.table::<FuelDemandPartRow>("FuelDemandParts", 324);
    out.table::<ResourceOriginRow>("ResourceOrigins", 332);
    out.table::<ResourceRightRow>("ResourceRights", 333);
    out.table::<CountryOilFactorRow>("CountryOilFactors", 334);
    out.table::<StateTemporaryResourceRow>("StateTemporaryResources", 335);
    out.table::<ConvoyClientRow>("ConvoyClients", 336);
    out.table::<TradeRouteRow>("TradeRoutes", 337);
    out.table::<RegionalConvoyEfficiencyRow>("RegionalConvoyEfficiency", 338);
    out.table::<IndustrialOrganisationDetailsRow>("IndustrialOrganisationDetails", 342);
    out.table::<IndustrialOrganisationPoliciesRow>("IndustrialOrganisationPolicies", 343);
    out.table::<VariantChangeRow>("VariantChanges", 344);
    out.table::<VariantBonusSnapshotRow>("VariantBonusSnapshots", 345);
    out.table::<DesignCountryModifierRow>("DesignCountryModifiers", 346);
    out.table::<DesignCountryTemplatesRow>("DesignCountryTemplates", 347);
    out.table::<DesignObserverContextRow>("DesignObserverContext", 348);
    out.table::<DesignOrganisationLivenessRow>("DesignOrganisationLiveness", 349);
    out.table::<CombatLogGroupRow>("CombatLogGroups", 375);
    out.table::<CombatLogMonthRow>("CombatLogMonths", 376);
    out.table::<CombatLogManpowerRow>("CombatLogManpower", 377);
    out.table::<CombatLogTemplateRow>("CombatLogTemplates", 378);
    out.table::<CombatLogReferenceRow>("CombatLogReferences", 379);
    out.table::<CombatLogBattleRow>("CombatLogBattles", 380);
    out.table::<CombatLogEnemyEquipmentRow>("CombatLogEnemyEquipment", 381);
    out.table::<CombatLogBattleSideRow>("CombatLogBattleSides", 382);
    out.table::<CombatLogBattleEquipmentRow>("CombatLogBattleEquipment", 383);
    out.table::<CombatLogBattleModifierRow>("CombatLogBattleModifiers", 384);
    out.table::<CombatLogBattleCountryRow>("CombatLogBattleCountries", 385);
    out.table::<CombatLogObserverRow>("CombatLogObservers", 386);
    out.table::<CountryMarketRow>("CountryMarket", 397);
    out.table::<MarketContractTermsRow>("MarketContractTerms", 398);
    out.table::<LendLeaseAgreementRow>("LendLeaseAgreements", 399);
    out.table::<MarketEventRow>("MarketEvents", 400);
    out.table::<CountryUnitBonusRow>("CountryUnitBonuses", 420);
    out.table::<StrategicRegionWeightRow>("StrategicRegionWeights", 516);
    out.table::<StateBuildingInputRow>("StateBuildingInputs", 517);
    out.table::<FuelAwardRecipientRow>("FuelAwardRecipients", 521);
    out.table::<CombatLogObserverRow>("LandCombatResultObservers", 524);
    out.table::<ProductionLineConversionRow>("ProductionLineConversions", 529);
    out.table::<SubunitDesignRow>("SubunitDesigns", 530);
    out.table::<CountryEquipmentModuleRow>("CountryEquipmentModules", 533);
    out.table::<EquipmentAvailabilityRow>("EquipmentAvailability", 534);
    out.table::<EventFeedHistoryRow>("EventFeedHistory", 306);
    out.table::<NuclearStrikeRow>("NuclearStrikes", 322);
    out.table::<MapEventsRow>("MapEvents", 325);
    out.table::<CharacterRow>("Characters", 72);
    out.table::<CountryLeaderRoleRow>("CountryLeaderRoles", 73);
    out.table::<AdvisorRoleRow>("AdvisorRoles", 74);
    out.table::<UnitLeaderRow>("UnitLeaders", 75);
    out.table::<UnitLeaderTraitRow>("UnitLeaderTraits", 76);
    out.table::<UnitLeaderTraitExperienceRow>("UnitLeaderTraitExperience", 77);
    out.table::<ActiveAbilityRow>("ActiveAbilities", 78);
    out.table::<IntelligenceAgencyRow>("IntelligenceAgencies", 82);
    out.table::<OperativeMembershipRow>("OperativeMemberships", 83);
    out.table::<CryptologyRow>("Cryptology", 84);
    out.table::<IntelNetworkRow>("IntelNetworks", 85);
    out.table::<OperationRow>("Operations", 88);
    out.table::<OperationAssignmentRow>("OperationAssignments", 89);
    out.table::<OperationTokensRow>("OperationTokens", 120);
    out.table::<UnitIntelRow>("UnitIntel", 127);
    out.table::<ScientistRow>("Scientists", 142);
    out.table::<ScientistSkillRow>("ScientistSkills", 143);
    out.table::<CountryIntelRow>("CountryIntel", 146);
    out.table::<HiredAdvisorRow>("HiredAdvisors", 193);
    out.table::<CountryCharacterRow>("CountryCharacters", 219);
    out.table::<AdvisorTokenRow>("AdvisorTokens", 222);
    out.table::<FactionAdvisorRow>("FactionAdvisors", 223);
    out.table::<CountryCharacterRow>("CountryRetiredCharacters", 244);
    out.table::<CharacterRoleTraitRow>("CharacterRoleTraits", 245);
    out.table::<CharacterOperativeRow>("CharacterOperatives", 246);
    out.table::<AvailableAdvisorRow>("AvailableAdvisors", 271);
    out.table::<CapturedOperativeReferenceRow>("CapturedOperativeReferences", 275);
    out.table::<AgencyUpgradeLevelRow>("AgencyUpgradeLevels", 284);
    out.table::<OperationCompletionRow>("OperationCompletions", 285);
    out.table::<OperativeMissionRow>("OperativeMissions", 329);
    out.table::<StrategicOperativeRow>("StrategicOperatives", 330);
    out.table::<AgencyOperationBuffersRow>("AgencyOperationBuffers", 331);
    out.table::<ScientistDailyRow>("ScientistDaily", 360);
    out.table::<IntelNetworkSummaryRow>("IntelNetworkSummaries", 401);
    out.table::<PropagandaEffortRow>("PropagandaEfforts", 402);
    out.table::<IntelContributionRow>("IntelContributions", 403);
    out.table::<IntelSourceRow>("IntelSources", 404);
    out.table::<IntelNetworkAuxiliaryRow>("IntelNetworkAuxiliaries", 405);
    out.table::<DivisionRow>("Divisions", 6);
    out.table::<LandCombatRow>("LandCombats", 12);
    out.table::<ArmyOrderRow>("ArmyOrders", 19);
    out.table::<PreferredTacticRow>("PreferredTactics", 31);
    out.table::<CountryTacticUnlockRow>("CountryTacticUnlocks", 32);
    out.table::<ProvinceSupplyRow>("ProvinceSupply", 55);
    out.table::<HubMotorizationRow>("HubMotorization", 56);
    out.table::<DisruptedSupplyRow>("DisruptedSupply", 57);
    out.table::<ForeignHomebaseRow>("ForeignHomebases", 58);
    out.table::<RailCooldownRow>("RailCooldowns", 98);
    out.table::<RailEdgeRow>("RailEdges", 99);
    out.table::<LandTheatreRow>("LandTheatres", 100);
    out.table::<LandTheatreGroupRow>("LandTheatreGroups", 101);
    out.table::<LandTheatreMemberRow>("LandTheatreMembers", 102);
    out.table::<VolunteerHostRow>("VolunteerHosts", 124);
    out.table::<TheatreAreaRow>("TheatreAreas", 125);
    out.table::<StationedUnitRow>("StationedUnits", 126);
    out.table::<OrdersGroupRow>("OrdersGroups", 138);
    out.table::<OrdersGroupMemberRow>("OrdersGroupMembers", 139);
    out.table::<ArmyGroupMemberRow>("ArmyGroupMembers", 140);
    out.table::<LandCombatProgressRow>("LandCombatProgress", 148);
    out.table::<DivisionMovementRow>("DivisionMovement", 150);
    out.table::<DivisionStatusRow>("DivisionStatus", 151);
    out.table::<ArmyOrderPlanRow>("ArmyOrderPlans", 153);
    out.table::<OrdersGroupPlanRow>("OrdersGroupPlans", 154);
    out.table::<FrontRow>("Fronts", 155);
    out.table::<SupplyNodeRow>("SupplyNodes", 159);
    out.table::<TrainInventoryRow>("TrainInventory", 160);
    out.table::<LandCombatDetailsRow>("LandCombatDetails", 161);
    out.table::<LandCombatDivisionRow>("LandCombatDivisions", 162);
    out.table::<LandCombatModifierRow>("LandCombatModifiers", 163);
    out.table::<NavalCombatDetailsRow>("NavalCombatDetails", 164);
    out.table::<NavalCombatShipRow>("NavalCombatShips", 165);
    out.table::<NavalCombatResultDetailsRow>("NavalCombatResultDetails", 166);
    out.table::<DivisionEtaInputsRow>("DivisionEtaInputs", 175);
    out.table::<FactionTheatreRow>("FactionTheatres", 187);
    out.table::<SentVolunteerRow>("SentVolunteers", 197);
    out.table::<DivisionRetreatBanRow>("DivisionRetreatBans", 214);
    out.table::<InvasionPreparationRow>("InvasionPreparations", 218);
    out.table::<LandCombatSideRow>("LandCombatSides", 224);
    out.table::<NavalCombatAirBaseWingHandlesRow>("NavalCombatAirBaseWingHandles", 251);
    out.table::<DivisionCensusRow>("DivisionCensus", 268);
    out.table::<DivisionLandInputsRow>("DivisionLandInputs", 298);
    out.table::<LandCombatResultsRow>("LandCombatResults", 299);
    out.table::<DestroyedDivisionsRow>("DestroyedDivisions", 300);
    out.table::<LandEventCoverageRow>("LandEventCoverage", 301);
    out.table::<LandCombatDivisionModifierRow>("LandCombatDivisionModifiers", 323);
    out.table::<DivisionHistoryRow>("DivisionHistory", 350);
    out.table::<DivisionPanelSourceRow>("DivisionPanelSources", 351);
    out.table::<DivisionPanelStatsRow>("DivisionPanelStats", 352);
    out.table::<CountryTemplateStateRow>("CountryTemplateState", 387);
    out.table::<DivisionModelInputRow>("DivisionModelInputs", 421);
    out.table::<CombatEngagementRefreshRow>("CombatEngagementRefreshes", 519);
    out.table::<LandCombatEdgesRow>("LandCombatEdges", 520);
    out.table::<LandDivisionDamageRow>("LandDivisionDamage", 525);
    out.table::<FleetRow>("Fleets", 13);
    out.table::<TaskForceRow>("TaskForces", 14);
    out.table::<ShipRow>("Ships", 15);
    out.table::<NavalCombatRow>("NavalCombats", 16);
    out.table::<NavalCombatParticipantRow>("NavalCombatParticipants", 17);
    out.table::<NavalMissionTaskForceRow>("NavalMissionTaskForces", 253);
    out.table::<NavalMissionLedgerRow>("NavalMissionLedgers", 254);
    out.table::<NavalMissionCountryRow>("NavalMissionCountries", 255);
    out.table::<NavalMissionCommanderRow>("NavalMissionCommanders", 256);
    out.table::<ReservedNearestNavyRow>("ReservedNearestNavies", 308);
    out.table::<ReservedNearestBaseRow>("ReservedNearestBases", 309);
    out.table::<TransportNavyRow>("TransportNavies", 310);
    out.table::<TransportLedgerRow>("TransportLedgers", 311);
    out.table::<TransportReceiverRow>("TransportReceivers", 312);
    out.table::<TransportSearchRegionRow>("TransportSearchRegions", 313);
    out.table::<TransportSpottingOwnerRow>("TransportSpottingOwners", 314);
    out.table::<TransportSpottingRegionRow>("TransportSpottingRegions", 315);
    out.table::<TransportAirRootRow>("TransportAirRoots", 316);
    out.table::<TransportAirRegionRow>("TransportAirRegions", 317);
    out.table::<TransportRiskShipsRow>("TransportRiskShips", 318);
    out.table::<NavalRepairCountryRow>("NavalRepairCountries", 388);
    out.table::<NavalRepairFleetRow>("NavalRepairFleets", 389);
    out.table::<NavalRepairTaskForceRow>("NavalRepairTaskForces", 390);
    out.table::<NavalTaskForceCompositionRow>("NavalTaskForceComposition", 391);
    out.table::<NavalRepairBaseRow>("NavalRepairBases", 392);
    out.table::<NavalRepairQueueRow>("NavalRepairQueue", 393);
    out.table::<NavalRefitShipRow>("NavalRefitShips", 394);
    out.table::<NavalRefitProgressRow>("NavalRefitProgress", 395);
    out.table::<NavalRepairChildRow>("NavalRepairChildren", 396);
    out.table::<NavalRegionalMineRow>("NavalRegionalMines", 416);
    out.table::<NavalAccidentReportRow>("NavalAccidentReports", 417);
    out.table::<NavalMissionTaskForceRow>("NavalDominanceTaskForceRanges", 418);
    out.table::<NavalPatrolMissionInputRow>("NavalPatrolMissionInputs", 419);
    out.table::<FocusRow>("Focus", 20);
    out.table::<CompletedFocusRow>("CompletedFocuses", 21);
    out.table::<ResearchTechnologyRow>("ResearchTechnologies", 22);
    out.table::<ResearchSlotRow>("ResearchSlots", 23);
    out.table::<TechnologyDefinitionRow>("TechnologyDefinitions", 24);
    out.table::<PoliticsRow>("Politics", 25);
    out.table::<PoliticalPartyRow>("PoliticalParties", 26);
    out.table::<ActiveIdeaRow>("ActiveIdeas", 27);
    out.table::<DecisionCountsRow>("DecisionCounts", 28);
    out.table::<DecisionRow>("Decisions", 29);
    out.table::<DynamicModifierRow>("DynamicModifiers", 30);
    out.table::<TechSharingGroupRow>("TechSharingGroups", 33);
    out.table::<TechSharingMemberRow>("TechSharingMembers", 34);
    out.table::<PowerBalanceRow>("PowerBalances", 35);
    out.table::<PowerBalanceMemberRow>("PowerBalanceMembers", 36);
    out.table::<PowerBalanceRangeRow>("PowerBalanceRanges", 37);
    out.table::<PowerBalanceOverrideRow>("PowerBalanceOverrides", 38);
    out.table::<CountryExperienceRow>("CountryExperience", 59);
    out.table::<OccupationSettingsRow>("OccupationSettings", 65);
    out.table::<StateOccupationLawRow>("StateOccupationLaws", 66);
    out.table::<StateGarrisonRow>("StateGarrisons", 67);
    out.table::<StateAssignedManpowerRow>("StateAssignedManpower", 68);
    out.table::<CountryOccupationReserveManpowerRow>("CountryOccupationReserveManpower", 69);
    out.table::<StateResistanceRow>("StateResistance", 70);
    out.table::<CountryCollaborationRow>("CountryCollaboration", 71);
    out.table::<CapitulationRow>("Capitulation", 79);
    out.table::<SubjectRow>("Subjects", 80);
    out.table::<AutonomyRow>("Autonomy", 81);
    out.table::<ScriptFlagRow>("ScriptFlags", 86);
    out.table::<ScriptVariablesRow>("ScriptVariables", 87);
    out.table::<PeaceConferenceRow>("PeaceConferences", 117);
    out.table::<LexicalTokenRow>("LexicalTokens", 121);
    out.table::<WorldTensionRow>("WorldTension", 134);
    out.table::<ThreatSourceRow>("ThreatSources", 135);
    out.table::<ThreatCountryAggregateRow>("ThreatCountryAggregates", 136);
    out.table::<IncomingDiplomaticActionRow>("IncomingDiplomaticActions", 141);
    out.table::<RelationOpinionRow>("RelationOpinions", 144);
    out.table::<RelationTupleRow>("RelationTuples", 145);
    out.table::<StateFlagRow>("StateFlags", 152);
    out.table::<ResearchInputRow>("ResearchInputs", 178);
    out.table::<ResearchAppliedBonusRow>("ResearchAppliedBonuses", 179);
    out.table::<ResearchModifierRow>("ResearchModifiers", 180);
    out.table::<RelationLinkRow>("RelationLinks", 184);
    out.table::<SliceReadRow>("SliceReads", 185);
    out.table::<ModifierDefinitionRow>("ModifierDefinitions", 192);
    out.table::<CountryStabilityInputRow>("CountryStabilityInputs", 194);
    out.table::<CountryStabilityLineRow>("CountryStabilityLines", 195);
    out.table::<StateDynamicModifierRow>("StateDynamicModifiers", 207);
    out.table::<CountryWarRow>("CountryWars", 209);
    out.table::<BorderConflictRow>("BorderConflicts", 211);
    out.table::<CountryCommandPowerRow>("CountryCommandPower", 213);
    out.table::<StateCoreRow>("StateCores", 215);
    out.table::<PartyLeaderRow>("PartyLeaders", 220);
    out.table::<CountryCivilWarRow>("CountryCivilWars", 221);
    out.table::<GlobalSavedEventTargetRow>("GlobalSavedEventTargets", 257);
    out.table::<OwnedWargoalRow>("OwnedWargoals", 272);
    out.table::<TimedIdeaRow>("TimedIdeas", 273);
    out.table::<DecisionRandomItemRow>("DecisionRandomItems", 274);
    out.table::<CountryExperienceGainRow>("CountryExperienceGains", 280);
    out.table::<CountryPowerDailyRow>("CountryPowerDaily", 286);
    out.table::<CountryPowerChangeRow>("CountryPowerChanges", 287);
    out.table::<CountryPowerDailyCostRow>("CountryPowerDailyCosts", 288);
    out.table::<GovernmentChangeRow>("GovernmentChanges", 289);
    out.table::<PoliticsCaptureCoverageRow>("PoliticsCaptureCoverage", 290);
    out.table::<ScriptVariableNameRow>("ScriptVariableNames", 522);
    out.table::<ScriptVariableValueRow>("ScriptVariableValues", 523);
    out.table::<RadarCoverageRow>("RadarCoverage", 123);
    out.table::<ProvinceNameRow>("ProvinceNames", 147);
    out.table::<CountryAppearanceRow>("CountryAppearance", 156);
    out.table::<ArmyIconInputRow>("ArmyIconInputs", 157);
    out.table::<ShipModelRow>("ShipModels", 158);
    out.table::<ProvinceUnitOrderRow>("ProvinceUnitOrder", 167);
    out.table::<CharacterPortraitRow>("CharacterPortraits", 168);
    out.table::<LeaderPortraitRow>("LeaderPortraits", 169);
    out.table::<TaskForceCounterInputRow>("TaskForceCounterInputs", 170);
    out.table::<FleetCounterInputRow>("FleetCounterInputs", 171);
    out.table::<CountryCounterInputRow>("CountryCounterInputs", 172);
    out.table::<OrdersGroupCounterInputRow>("OrdersGroupCounterInputs", 173);
    out.table::<LeaderPortraitPathRow>("LeaderPortraitPaths", 174);
    out.table::<NavalBaseRow>("NavalBases", 177);
    out.table::<SimulationFeatureRow>("SimulationFeatures", 181);
    out.table::<CountryVisibilityRow>("CountryVisibility", 182);
    out.table::<StateVisibilityRow>("StateVisibility", 183);
    out.table::<DivisionTemplateIconRow>("DivisionTemplateIcons", 186);
    out.table::<RailwayGunCounterInputRow>("RailwayGunCounterInputs", 188);
    out.table::<LocalPlayerRow>("LocalPlayer", 234);
    out.table::<FloatingHarborDeploymentRow>("FloatingHarborDeployments", 242);
    out.table::<FacilityMapFlagRow>("FacilityMapFlags", 243);
    out.table::<ReservedCountryNamingRow>("ReservedCountryNaming", 276);
    out.table::<BattleSoundRow>("BattleSounds", 328);
    out.table::<LandUnitOrderRow>("LandUnitOrder", 515);
    out.table::<ProjectProgramRow>("ProjectPrograms", 110);
    out.table::<ProjectRow>("Projects", 111);
    out.table::<ProjectHistoryRow>("ProjectHistory", 112);
    out.table::<ProjectBreakthroughRow>("ProjectBreakthroughs", 113);
    out.table::<NukeRow>("Nukes", 114);
    out.table::<RaidCountryRow>("RaidCountries", 115);
    out.table::<RaidRow>("Raids", 116);
    out.table::<RaidTargetRow>("RaidTargets", 176);
    out.table::<RaidTargetStatusRow>("RaidTargetStatuses", 198);
    out.table::<RaidCooldownRow>("RaidCooldowns", 199);
    out.table::<RaidPathDistanceRow>("RaidPathDistances", 200);
    out.table::<RaidCountryInputRow>("RaidCountryInputs", 201);
    out.table::<RaidAirSiteRow>("RaidAirSites", 203);
    out.table::<AceRangeInputRow>("AceRangeInputs", 204);
    out.table::<RaidPlayerAllowedTypeRow>("RaidPlayerAllowedTypes", 212);
    out.table::<RaidSpeedInputRow>("RaidSpeedInputs", 216);
    out.table::<RaidEquipmentRow>("RaidEquipment", 217);
    out.table::<RaidFacilityRow>("RaidFacilities", 237);
    out.table::<RaidAirScoreRow>("RaidAirScores", 238);
    out.table::<RaidIntelInputRow>("RaidIntelInputs", 239);
    out.table::<RaidTooltipOperandRow>("RaidTooltipOperands", 240);
    out.table::<CountryGameScoreInputRow>("CountryGameScoreInputs", 281);
    out.table::<AirWingGameScoreStatsRow>("AirWingGameScoreStats", 282);
    out.table::<GameScoreMultiplierRow>("GameScoreMultipliers", 283);
    out.table::<WarOwnedRelationRow>("WarOwnedRelations", 291);
    out.table::<WarRelationGoalRow>("WarRelationGoals", 292);
    out.table::<WarOverviewCountryRow>("WarOverviewCountries", 293);
    out.table::<WarNameRuleRow>("WarNameRules", 294);
    out.table::<PeaceSettlementRow>("PeaceSettlements", 295);
    out.table::<PeaceSettlementRow>("PeaceBids", 296);
    out.table::<CountryWargoalRow>("CountryWargoals", 339);
    out.table::<WargoalTargetRow>("WargoalTargets", 340);
    out.table::<WargoalJustificationRow>("WargoalJustifications", 341);
    out.table::<DoctrineFolderRow>("DoctrineFolders", 353);
    out.table::<DoctrineTrackRow>("DoctrineTracks", 354);
    out.table::<DoctrineLeaderMasteryRow>("DoctrineLeaderMastery", 355);
    out.table::<DoctrineCostReductionRow>("DoctrineCostReductions", 356);
    out.table::<DoctrineMasteryGrantRow>("DoctrineMasteryGrants", 357);
    out.table::<DoctrineEquipmentBonusRow>("DoctrineEquipmentBonuses", 358);
    out.table::<DoctrineCountryRow>("DoctrineCountries", 359);
    out.table::<FactionAccountRow>("FactionAccounts", 361);
    out.table::<FactionResearchRow>("FactionResearch", 362);
    out.table::<FactionMinimumUpgradeRow>("FactionMinimumUpgrades", 363);
    out.table::<FactionDoctrineRow>("FactionDoctrine", 364);
    out.table::<FactionProjectionRow>("FactionProjection", 365);
    out.table::<FactionResourceRow>("FactionResources", 366);
    out.table::<FactionGoalStatusRow>("FactionGoalStatus", 367);
    out.table::<FactionGoalEntryRow>("FactionGoalEntries", 368);
    out.table::<FactionRuleRow>("FactionRules", 369);
    out.table::<FactionProgramRow>("FactionPrograms", 370);
    out.table::<FactionManpowerRow>("FactionManpower", 371);
    out.table::<FactionUnlockRow>("FactionUnlocks", 372);
    out.table::<FactionVariableRow>("FactionVariables", 373);
    out.table::<FactionAdvisorModifierRow>("FactionAdvisorModifiers", 374);
    out.table::<WarParticipationRow>("WarParticipation", 411);
    out.table::<WarCapturedProvinceRow>("WarCapturedProvinces", 412);
    out.table::<WarLendLeaseHistoryRow>("WarLendLeaseHistories", 413);
    out.table::<SunkConvoyRow>("SunkConvoys", 97);
    out.table::<NavalResultRow>("NavalResults", 106);
    out.table::<NavalResultMemberRow>("NavalResultMembers", 107);
    out.table::<NavalResultCountryRow>("NavalResultCountries", 108);
    out.table::<SunkShipsRow>("SunkShips", 109);
    out.table::<WeatherRegionRow>("WeatherRegions", 118);
    out.table::<WeatherProvinceRow>("WeatherProvinces", 119);
    out.table::<NavalSupremacyRow>("NavalSupremacy", 122);
    out.table::<NavalRegionAccessRow>("NavalRegionAccess", 210);
    out.table::<NavalMineLevelRow>("NavalMineLevels", 228);
    out.table::<TaskForceMapMotionRow>("TaskForceMapMotion", 241);
    out.table::<NavalProvinceCombatRow>("NavalProvinceCombats", 247);
    out.table::<NavalCombatTransferRow>("NavalCombatTransfers", 248);
    out.table::<NavalTransferUnitRow>("NavalTransferUnits", 249);
    out.table::<TaskForceMissionRow>("TaskForceMissions", 250);
    out.table::<NavalResultSourceRow>("NavalResultSources", 302);
    out.table::<TemperatureContentRow>("TemperatureContent", 532);
    out.table::<ClockRow>("Clock", 0);
    out.table::<CampaignRow>("Campaign", 1);
    out.table::<CountryRow>("Countries", 2);
    out.table::<CountryLinkRow>("CountryLinks", 3);
    out.table::<ProvinceRow>("Provinces", 4);
    out.table::<StateRow>("States", 5);
    out.table::<WarRelationRow>("WarRelations", 7);
    out.table::<FactionRow>("Factions", 8);
    out.table::<FactionMemberRow>("FactionMembers", 9);
    out.table::<PlayerRow>("Players", 10);
    out.table::<HumanControllerRow>("HumanControllers", 11);
    out.table::<ReserveModifierBreakdownRow>("ReserveModifierBreakdowns", 258);
    out.table::<PowerBalanceModifierBreakdownRow>("PowerBalanceModifierBreakdowns", 259);
    out.table::<NavalModifierBreakdownRow>("NavalModifierBreakdowns", 270);
    out.table::<AttritionModifierBreakdownRow>("AttritionModifierBreakdowns", 277);
    out.table::<OwnerTransportSpeedRow>("OwnerTransportSpeeds", 326);
    out.table::<ReserveModifierTreeRow>("ReserveModifierTrees", 327);
    out.table::<MovementStateTermRow>("MovementStateTerms", 406);
    out.table::<CoreSupplyAccessRow>("CoreSupplyAccess", 407);
    out.table::<CountryUnitSpeedEntryRow>("CountryUnitSpeedEntries", 408);
    out.table::<RiverRelationRow>("RiverRelations", 409);
    out.table::<OwnerTransportSpeedRow>("DivisionTransportSpeeds", 410);
}

pub trait Show { fn show(&self, o: &mut String); }
macro_rules! show_number { ($($t:ty),*) => { $(impl Show for $t { fn show(&self, o: &mut String) { write!(o, "{self}").unwrap() } })* } }
show_number!(u8, u16, u32, u64, i8, i16, i32, i64, usize);
impl Show for bool { fn show(&self, o: &mut String) { o.push(if *self { 'y' } else { 'n' }) } }
fn show_all<T: Show>(xs: &[T], o: &mut String) { o.push('['); for x in xs { x.show(o); o.push(',') } o.push(']') }
impl Show for String { fn show(&self, o: &mut String) { show_all(self.as_bytes(), o) } }
impl<T: Show> Show for Vec<T> { fn show(&self, o: &mut String) { show_all(self, o) } }
impl<T: Show, const N: usize> Show for [T; N] { fn show(&self, o: &mut String) { show_all(self, o) } }
impl<T: Show> Show for Option<T> { fn show(&self, o: &mut String) { match self { Some(x) => { o.push('+'); x.show(o) } None => o.push('-') } } }
impl<T: Show, E: Show> Show for Result<T, E> { fn show(&self, o: &mut String) { match self { Ok(x) => { o.push_str("Ok"); x.show(o) } Err(x) => { o.push_str("Err"); x.show(o) } } } }
impl<T: Show> Show for Recorded<T> { fn show(&self, o: &mut String) { match self { Recorded::Value(x) => { o.push('!'); x.show(o) } _ => o.push('?') } } }
impl<T: Show> Show for Witnessed<T> { fn show(&self, o: &mut String) { self.0.show(o) } }
impl<T: Show> Show for Arc<T> { fn show(&self, o: &mut String) { (**self).show(o) } }
impl Show for Retired { fn show(&self, o: &mut String) { o.push('.') } }
impl<T> Show for RetiredNested<T> { fn show(&self, o: &mut String) { o.push('.') } }
impl<T> Show for RetiredKept<T> { fn show(&self, o: &mut String) { o.push('.') } }
macro_rules! show_first { ($($t:ident),*) => { $(impl Show for $t { fn show(&self, o: &mut String) { self.0.show(o) } })* } }
impl Show for RetiredAccount { fn show(&self, o: &mut String) { o.push('-') } }
show_first!(RetiredI64, RetiredI32, RetiredU8, RetiredBool, RetiredU32, RetiredU64, RetiredOptionalI64, RetiredU32List);
macro_rules! show_code { ($($t:ident),*) => { $(impl Show for $t { fn show(&self, o: &mut String) { write!(o, "#{}", *self as u16).unwrap() } })* } }
show_code!(GovernmentCause, PowerAction, PowerCause, PowerCurrency, PowerDailyCostKind, PowerObjectKind, PowerOperation, PowerOriginKind, PowerSite);
fn show_hour(name: &str, hour: i32, o: &mut String) { write!(o, "{name}{hour}").unwrap() }
impl Show for PacketHour { fn show(&self, o: &mut String) { match self { Self::Host => o.push_str("Host"), Self::Stamped(h) => show_hour("Stamped", *h, o), #[allow(unreachable_patterns)] _ => o.push_str("Other") } } }
impl Show for FuelAwardDayHour { fn show(&self, o: &mut String) { match self { Self::Host => o.push_str("Host"), Self::Stamped(h) => show_hour("Stamped", *h, o), Self::Historical(h) => show_hour("Historical", *h, o) } } }
impl Show for FuelDemandHour { fn show(&self, o: &mut String) { match self { Self::Host => o.push_str("Host"), Self::Stamped(h) => show_hour("Stamped", *h, o), Self::Historical(h) => show_hour("Historical", *h, o) } } }
impl Show for SpottingSample { fn show(&self, o: &mut String) { self.captured().show(o) } }
fn show_list<'a, T: Show + 'a>(xs: impl IntoIterator<Item = &'a T>, o: &mut String) { o.push('['); for x in xs { x.show(o); o.push(',') } o.push(']') }
impl Show for ManpowerReferences { fn show(&self, o: &mut String) { show_list(self.iter(), o) } }
impl Show for TemperatureWitness { fn show(&self, o: &mut String) { self.get().show(o) } }
impl Show for SharedMarketPool { fn show(&self, o: &mut String) { self.0.show(o) } }
impl Show for SharedMarketPriceLevels { fn show(&self, o: &mut String) { self.0.show(o) } }
impl Show for SharedMarketSubsidies { fn show(&self, o: &mut String) { self.0.show(o) } }
impl Show for SharedMarketVariables { fn show(&self, o: &mut String) { self.0.show(o) } }
impl Show for MapEventFaults { fn show(&self, o: &mut String) { self.bits().show(o) } }
impl Show for TemplateNameValue {
    fn show(&self, o: &mut String) {
        match self {
            Self::SameAsDivisionTemplates => o.push_str("Same"),
            Self::Changed { literal, fallback_key } => { o.push_str("Changed"); literal.show(o); fallback_key.show(o) }
        }
    }
}
impl Show for EventFeedText { fn show(&self, o: &mut String) { show_all(self.as_bytes(), o) } }
impl Show for EventFeedRoute { fn show(&self, o: &mut String) { write!(o, "{self:?}").unwrap() } }
impl Show for EventFeedEvent {
    fn show(&self, o: &mut String) {
        o.push('{');
        self.sequence.show(o); o.push(';'); self.hour.show(o); o.push(';'); self.source.show(o); o.push(';'); self.actor.show(o); o.push(';'); self.target.show(o); o.push(';');
        self.cause.show(o); o.push(';'); self.script.show(o); o.push('}')
    }
}
impl Show for decisions::DecisionChange {
    fn show(&self, o: &mut String) { write!(o, "Decision{:?},{},{},{},{:?}", self.operation, self.container, self.flags, self.ordinal, self.political_power).unwrap() }
}
impl Show for EventFeedScriptChange { fn show(&self, o: &mut String) { if let Self::Decision(x) = self { x.show(o) } else { write!(o, "{self:?}").unwrap() } } }

impl Show for AceDeath { fn show(&self, o: &mut String) { o.push('{'); o.push_str("killer_ace="); self.killer_ace.show(o); o.push(';'); o.push_str("killer_country="); self.killer_country.show(o); o.push(';'); o.push('}') } }
impl Show for AceRangeInputRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("canonical_slot="); self.canonical_slot.show(o); o.push(';'); o.push_str("ace="); self.ace.show(o); o.push(';'); o.push_str("wing="); self.wing.show(o); o.push(';'); o.push_str("alive="); self.alive.show(o); o.push(';'); o.push_str("range="); self.range.show(o); o.push(';'); o.push_str("type_range="); self.type_range.show(o); o.push(';'); o.push_str("normalization="); self.normalization.show(o); o.push(';'); o.push_str("fuel_modifier="); self.fuel_modifier.show(o); o.push(';'); o.push_str("combat_modifiers_known="); self.combat_modifiers_known.show(o); o.push(';'); o.push_str("speed_modifier_raw="); self.speed_modifier_raw.show(o); o.push(';'); o.push_str("attack_modifier_raw="); self.attack_modifier_raw.show(o); o.push(';'); o.push_str("defence_modifier_raw="); self.defence_modifier_raw.show(o); o.push(';'); o.push_str("type_speed_modifier_raw="); self.type_speed_modifier_raw.show(o); o.push(';'); o.push_str("type_combat_flags="); self.type_combat_flags.show(o); o.push(';'); o.push('}') } }
impl Show for ActiveAbilityRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("ordinal="); self.ordinal.show(o); o.push(';'); o.push_str("scope_country="); self.scope_country.show(o); o.push(';'); o.push_str("token="); self.token.show(o); o.push(';'); o.push_str("caster="); self.caster.show(o); o.push(';'); o.push_str("strategic_region="); self.strategic_region.show(o); o.push(';'); o.push_str("division_count="); self.division_count.show(o); o.push(';'); o.push_str("activation_hour="); self.activation_hour.show(o); o.push(';'); o.push_str("phase="); self.phase.show(o); o.push(';'); o.push_str("allocate_cost="); self.allocate_cost.show(o); o.push(';'); o.push_str("allocated_command_power="); self.allocated_command_power.show(o); o.push(';'); o.push_str("duration_hours="); self.duration_hours.show(o); o.push(';'); o.push_str("cooldown_hours="); self.cooldown_hours.show(o); o.push(';'); o.push_str("target_kind="); self.target_kind.show(o); o.push(';'); o.push('}') } }
impl Show for ActiveIdeaRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("ordinal="); self.ordinal.show(o); o.push(';'); o.push_str("token="); self.token.show(o); o.push(';'); o.push('}') } }
impl Show for AdvisorModifierCache { fn show(&self, o: &mut String) { o.push('{'); o.push_str("entries="); self.entries.show(o); o.push(';'); o.push('}') } }
impl Show for AdvisorRoleRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("character="); self.character.show(o); o.push(';'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("ordinal="); self.ordinal.show(o); o.push(';'); o.push_str("key="); self.key.show(o); o.push(';'); o.push_str("idea="); self.idea.show(o); o.push(';'); o.push_str("slot="); self.slot.show(o); o.push(';'); o.push_str("modifier_cache="); self.modifier_cache.show(o); o.push(';'); o.push_str("tooltip_keys="); self.tooltip_keys.show(o); o.push(';'); o.push('}') } }
impl Show for AdvisorTokenRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("ordinal="); self.ordinal.show(o); o.push(';'); o.push_str("token="); self.token.show(o); o.push(';'); o.push('}') } }
impl Show for AgencyBufferedOffer { fn show(&self, o: &mut String) { o.push('{'); o.push_str("definition="); self.definition.show(o); o.push(';'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("state="); self.state.show(o); o.push(';'); o.push_str("duration="); self.duration.show(o); o.push(';'); o.push('}') } }
impl Show for AgencyBufferedOperation { fn show(&self, o: &mut String) { o.push('{'); o.push_str("operation="); self.operation.show(o); o.push(';'); o.push_str("state="); self.state.show(o); o.push(';'); o.push('}') } }
impl Show for AgencyOperationBuffersRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("snapshot="); self.snapshot.show(o); o.push(';'); o.push_str("completed="); self.completed.show(o); o.push(';'); o.push_str("running="); self.running.show(o); o.push(';'); o.push_str("ready="); self.ready.show(o); o.push(';'); o.push_str("unready="); self.unready.show(o); o.push(';'); o.push_str("offers="); self.offers.show(o); o.push(';'); o.push('}') } }
impl Show for AgencyUpgradeLevelRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("ordinal="); self.ordinal.show(o); o.push(';'); o.push_str("definition_pointer="); self.definition_pointer.show(o); o.push(';'); o.push_str("branch_pointer="); self.branch_pointer.show(o); o.push(';'); o.push_str("upgrade_token="); self.upgrade_token.show(o); o.push(';'); o.push_str("branch_token="); self.branch_token.show(o); o.push(';'); o.push_str("level="); self.level.show(o); o.push(';'); o.push_str("identity_status="); self.identity_status.show(o); o.push(';'); o.push('}') } }
impl Show for AirAcePortraitInputs { fn show(&self, o: &mut String) { o.push('{'); o.push_str("cached="); self.cached.show(o); o.push(';'); o.push_str("culture="); self.culture.show(o); o.push(';'); o.push_str("fallback="); self.fallback.show(o); o.push(';'); o.push('}') } }
impl Show for AirAcePresentation { fn show(&self, o: &mut String) { o.push('{'); o.push_str("gender="); self.gender.show(o); o.push(';'); o.push_str("pool_index="); self.pool_index.show(o); o.push(';'); o.push_str("definition="); self.definition.show(o); o.push(';'); o.push_str("portrait="); self.portrait.show(o); o.push(';'); o.push('}') } }
impl Show for AirAceRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("id="); self.id.show(o); o.push(';'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("ordinal="); self.ordinal.show(o); o.push(';'); o.push_str("aircraft_type_mask="); self.aircraft_type_mask.show(o); o.push(';'); o.push_str("assigned_wing="); self.assigned_wing.show(o); o.push(';'); o.push_str("alive="); self.alive.show(o); o.push(';'); o.push_str("handled="); self.handled.show(o); o.push(';'); o.push_str("kill_type="); self.kill_type.show(o); o.push(';'); o.push_str("death="); self.death.show(o); o.push(';'); o.push_str("name="); self.name.show(o); o.push(';'); o.push_str("surname="); self.surname.show(o); o.push(';'); o.push_str("callsign="); self.callsign.show(o); o.push(';'); o.push_str("presentation="); self.presentation.show(o); o.push(';'); o.push('}') } }
impl Show for AirBaseCarrierInputs { fn show(&self, o: &mut String) { o.push('{'); o.push_str("registered_countries="); self.registered_countries.show(o); o.push(';'); o.push_str("host_name="); self.host_name.show(o); o.push(';'); o.push('}') } }
impl Show for AirBaseCountryOccurrence { fn show(&self, o: &mut String) { o.push('{'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("slot="); self.slot.show(o); o.push(';'); o.push('}') } }
impl Show for AirBaseRegistrationCarrierInputs { fn show(&self, o: &mut String) { o.push('{'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("fuel_demand_raw="); self.fuel_demand_raw.show(o); o.push(';'); o.push_str("fuel_allocated_raw="); self.fuel_allocated_raw.show(o); o.push(';'); o.push_str("pools="); self.pools.show(o); o.push(';'); o.push('}') } }
impl Show for AirBaseRegistrationRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("base="); self.base.show(o); o.push(';'); o.push_str("slot="); self.slot.show(o); o.push(';'); o.push_str("capacity_raw="); self.capacity_raw.show(o); o.push(';'); o.push_str("wings="); self.wings.show(o); o.push(';'); o.push_str("carrier="); self.carrier.show(o); o.push(';'); o.push_str("transport_planes="); self.transport_planes.show(o); o.push(';'); o.push_str("fuel_demand_raw="); self.fuel_demand_raw.show(o); o.push(';'); o.push_str("fuel_allocated_raw="); self.fuel_allocated_raw.show(o); o.push(';'); o.push('}') } }
impl Show for AirBaseRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("id="); self.id.show(o); o.push(';'); o.push_str("state="); self.state.show(o); o.push(';'); o.push_str("province="); self.province.show(o); o.push(';'); o.push_str("host="); self.host.show(o); o.push(';'); o.push_str("capacity="); self.capacity.show(o); o.push(';'); o.push_str("kind="); self.kind.show(o); o.push(';'); o.push_str("carrier="); self.carrier.show(o); o.push(';'); o.push('}') } }
impl Show for AirCombatDamage { fn show(&self, o: &mut String) { o.push('{'); o.push_str("cause="); self.cause.show(o); o.push(';'); o.push_str("amount="); self.amount.show(o); o.push(';'); o.push('}') } }
impl Show for AirCombatEquipment { fn show(&self, o: &mut String) { o.push('{'); o.push_str("variant="); self.variant.show(o); o.push(';'); o.push_str("amount_raw="); self.amount_raw.show(o); o.push(';'); o.push('}') } }
impl Show for AirCombatRecord { fn show(&self, o: &mut String) { o.push('{'); o.push_str("wing_id="); self.wing_id.show(o); o.push(';'); o.push_str("date="); self.date.show(o); o.push(';'); o.push_str("planes="); self.planes.show(o); o.push(';'); o.push_str("mission_mask="); self.mission_mask.show(o); o.push(';'); o.push_str("selection="); self.selection.show(o); o.push(';'); o.push_str("classification="); self.classification.show(o); o.push(';'); o.push_str("copied="); self.copied.show(o); o.push(';'); o.push_str("attributed_country="); self.attributed_country.show(o); o.push(';'); o.push_str("first_damage="); self.first_damage.show(o); o.push(';'); o.push_str("second_damage="); self.second_damage.show(o); o.push(';'); o.push_str("equipment="); self.equipment.show(o); o.push(';'); o.push('}') } }
impl Show for AirCountryRelationRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("kind="); self.kind.show(o); o.push(';'); o.push_str("ordinal="); self.ordinal.show(o); o.push(';'); o.push_str("other="); self.other.show(o); o.push(';'); o.push('}') } }
impl Show for AirDailyRosterRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("eligible="); self.eligible.show(o); o.push(';'); o.push('}') } }
impl Show for AirDamageEntry { fn show(&self, o: &mut String) { o.push('{'); o.push_str("side="); self.side.show(o); o.push(';'); o.push_str("date="); self.date.show(o); o.push(';'); o.push_str("wing_id="); self.wing_id.show(o); o.push(';'); o.push_str("classification="); self.classification.show(o); o.push(';'); o.push_str("channel="); self.channel.show(o); o.push(';'); o.push_str("cause="); self.cause.show(o); o.push(';'); o.push_str("amount="); self.amount.show(o); o.push(';'); o.push('}') } }
impl Show for AirGroundCrewRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("supply="); self.supply.show(o); o.push(';'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("region="); self.region.show(o); o.push(';'); o.push_str("enabled="); self.enabled.show(o); o.push(';'); o.push_str("supply_severity="); self.supply_severity.show(o); o.push(';'); o.push_str("supply_needed="); self.supply_needed.show(o); o.push(';'); o.push_str("supply_supplied="); self.supply_supplied.show(o); o.push(';'); o.push_str("supply_deficit_extra="); self.supply_deficit_extra.show(o); o.push(';'); o.push('}') } }
impl Show for AirHistoryEntry { fn show(&self, o: &mut String) { o.push('{'); o.push_str("side="); self.side.show(o); o.push(';'); o.push_str("date="); self.date.show(o); o.push(';'); o.push_str("wing_id="); self.wing_id.show(o); o.push(';'); o.push_str("classification="); self.classification.show(o); o.push(';'); o.push_str("region_owner="); self.region_owner.show(o); o.push(';'); o.push_str("planes="); self.planes.show(o); o.push(';'); o.push_str("mission_mask="); self.mission_mask.show(o); o.push(';'); o.push_str("selection="); self.selection.show(o); o.push(';'); o.push_str("copied="); self.copied.show(o); o.push(';'); o.push_str("attributed_country="); self.attributed_country.show(o); o.push(';'); o.push('}') } }
impl Show for AirHistoryWindow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("complete="); self.complete.show(o); o.push(';'); o.push_str("capacity="); self.capacity.show(o); o.push(';'); o.push_str("current="); self.current.show(o); o.push(';'); o.push_str("wrapped="); self.wrapped.show(o); o.push(';'); o.push('}') } }
impl Show for game_values::fuel_demand::AirInputs { fn show(&self, o: &mut String) { o.push('{'); o.push_str("reached="); self.reached.show(o); o.push(';'); o.push_str("mission_first="); self.mission_first.show(o); o.push(';'); o.push_str("mission_selected="); self.mission_selected.show(o); o.push(';'); o.push_str("mask="); self.mask.show(o); o.push(';'); o.push_str("veto="); self.veto.show(o); o.push(';'); o.push_str("counter="); self.counter.show(o); o.push(';'); o.push_str("limit="); self.limit.show(o); o.push(';'); o.push_str("override_reference="); self.override_reference.show(o); o.push(';'); o.push_str("override_resolved="); self.override_resolved.show(o); o.push(';'); o.push_str("planes="); self.planes.show(o); o.push(';'); o.push_str("capacity_threshold="); self.capacity_threshold.show(o); o.push(';'); o.push_str("capacity_divisor="); self.capacity_divisor.show(o); o.push(';'); o.push_str("active_count="); self.active_count.show(o); o.push(';'); o.push_str("base_fuel="); self.base_fuel.show(o); o.push(';'); o.push_str("country_modifier="); self.country_modifier.show(o); o.push(';'); o.push_str("ace="); self.ace.show(o); o.push(';'); o.push_str("ace_alive="); self.ace_alive.show(o); o.push(';'); o.push_str("ace_assigned_wing="); self.ace_assigned_wing.show(o); o.push(';'); o.push_str("ace_assigned_planes="); self.ace_assigned_planes.show(o); o.push(';'); o.push_str("ace_count="); self.ace_count.show(o); o.push(';'); o.push_str("ace_cap="); self.ace_cap.show(o); o.push(';'); o.push_str("ace_modifier="); self.ace_modifier.show(o); o.push(';'); o.push_str("ace_country_modifier="); self.ace_country_modifier.show(o); o.push(';'); o.push_str("air_weight="); self.air_weight.show(o); o.push(';'); o.push_str("mission_cost="); self.mission_cost.show(o); o.push(';'); o.push_str("period="); self.period.show(o); o.push(';'); o.push_str("region="); self.region.show(o); o.push(';'); o.push_str("context_counts="); self.context_counts.show(o); o.push(';'); o.push_str("context_thresholds="); self.context_thresholds.show(o); o.push(';'); o.push('}') } }
impl Show for AirLossEventRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("id="); self.id.show(o); o.push(';'); o.push_str("game_hour="); self.game_hour.show(o); o.push(';'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("region="); self.region.show(o); o.push(';'); o.push_str("native_cause="); self.native_cause.show(o); o.push(';'); o.push_str("family_base="); self.family_base.show(o); o.push(';'); o.push_str("credited_enemy="); self.credited_enemy.show(o); o.push(';'); o.push_str("amount_raw="); self.amount_raw.show(o); o.push(';'); o.push_str("opponent="); self.opponent.show(o); o.push(';'); o.push_str("daily_slot="); self.daily_slot.show(o); o.push(';'); o.push('}') } }
impl Show for AirMissionInputRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("wing="); self.wing.show(o); o.push(';'); o.push_str("coverage_raw="); self.coverage_raw.show(o); o.push(';'); o.push_str("reassignment_penalty_raw="); self.reassignment_penalty_raw.show(o); o.push(';'); o.push_str("last_target_province="); self.last_target_province.show(o); o.push(';'); o.push_str("reached_count="); self.reached_count.show(o); o.push(';'); o.push_str("reached_provinces="); self.reached_provinces.show(o); o.push(';'); o.push_str("definition_map_flags="); self.definition_map_flags.show(o); o.push(';'); o.push_str("cas_ratio_raw="); self.cas_ratio_raw.show(o); o.push(';'); o.push_str("interception_alert_gate="); self.interception_alert_gate.show(o); o.push(';'); o.push_str("current_type="); self.current_type.show(o); o.push(';'); o.push_str("effective_aircraft="); self.effective_aircraft.show(o); o.push(';'); o.push_str("normalization="); self.normalization.show(o); o.push(';'); o.push_str("detection_stat_13="); self.detection_stat_13.show(o); o.push(';'); o.push_str("detection_stat_14="); self.detection_stat_14.show(o); o.push(';'); o.push_str("patrol_disruption_raw="); self.patrol_disruption_raw.show(o); o.push(';'); o.push_str("patrol_attack_raw="); self.patrol_attack_raw.show(o); o.push(';'); o.push_str("patrol_defence_raw="); self.patrol_defence_raw.show(o); o.push(';'); o.push_str("patrol_speed_raw="); self.patrol_speed_raw.show(o); o.push(';'); o.push_str("patrol_wing_attack_raw="); self.patrol_wing_attack_raw.show(o); o.push(';'); o.push_str("patrol_wing_defence_raw="); self.patrol_wing_defence_raw.show(o); o.push(';'); o.push_str("patrol_night_applied_raw="); self.patrol_night_applied_raw.show(o); o.push(';'); o.push('}') } }
impl Show for AirMissionNormalization { fn show(&self, o: &mut String) { o.push('{'); o.push_str("night_stat="); self.night_stat.show(o); o.push(';'); o.push_str("modifiers="); self.modifiers.show(o); o.push(';'); o.push('}') } }
impl Show for AirNavalPatrolCombatRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("ordinal="); self.ordinal.show(o); o.push(';'); o.push_str("province="); self.province.show(o); o.push(';'); o.push_str("region="); self.region.show(o); o.push(';'); o.push('}') } }
impl Show for AirNavalPatrolHistoryRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("region="); self.region.show(o); o.push(';'); o.push_str("level="); self.level.show(o); o.push(';'); o.push_str("index="); self.index.show(o); o.push(';'); o.push_str("enemy_ships_sunk_raw="); self.enemy_ships_sunk_raw.show(o); o.push(';'); o.push_str("our_fighters_lost_raw="); self.our_fighters_lost_raw.show(o); o.push(';'); o.push_str("scenario_channels="); self.scenario_channels.show(o); o.push(';'); o.push_str("menu="); self.menu.show(o); o.push(';'); o.push_str("window="); self.window.show(o); o.push(';'); o.push('}') } }
impl Show for AirNormalizationEntry { fn show(&self, o: &mut String) { o.push('{'); o.push_str("present="); self.present.show(o); o.push(';'); o.push_str("raw="); self.raw.show(o); o.push(';'); o.push('}') } }
impl Show for game_values::air_power::Menu { fn show(&self, o: &mut String) { o.push('{'); o.push_str("coverage="); self.coverage.show(o); o.push(';'); o.push_str("reductions="); self.reductions.show(o); o.push(';'); o.push_str("contributions="); self.contributions.show(o); o.push(';'); o.push('}') } }
impl Show for AirReferenceWitnessRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("handle="); self.handle.show(o); o.push(';'); o.push_str("base_kind="); self.base_kind.show(o); o.push(';'); o.push_str("state="); self.state.show(o); o.push(';'); o.push_str("province="); self.province.show(o); o.push(';'); o.push_str("host="); self.host.show(o); o.push(';'); o.push_str("host_owner="); self.host_owner.show(o); o.push(';'); o.push_str("host_without_task_force="); self.host_without_task_force.show(o); o.push(';'); o.push('}') } }
impl Show for AirRegionCombatRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("region="); self.region.show(o); o.push(';'); o.push_str("owner="); self.owner.show(o); o.push(';'); o.push_str("own="); self.own.show(o); o.push(';'); o.push_str("foreign="); self.foreign.show(o); o.push(';'); o.push('}') } }
impl Show for AirRegionDamageRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("region="); self.region.show(o); o.push(';'); o.push_str("entries="); self.entries.show(o); o.push(';'); o.push('}') } }
impl Show for AirRegionHistoryRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("region="); self.region.show(o); o.push(';'); o.push_str("entries="); self.entries.show(o); o.push(';'); o.push('}') } }
impl Show for AirRegionalMissionRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("wing="); self.wing.show(o); o.push(';'); o.push_str("ordinal="); self.ordinal.show(o); o.push(';'); o.push_str("active_order="); self.active_order.show(o); o.push(';'); o.push('}') } }
impl Show for AirSortieBaseCountryRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("base="); self.base.show(o); o.push(';'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("capacity_raw="); self.capacity_raw.show(o); o.push(';'); o.push_str("supply_raw="); self.supply_raw.show(o); o.push(';'); o.push_str("fuel_demand_raw="); self.fuel_demand_raw.show(o); o.push(';'); o.push_str("fuel_allocated_raw="); self.fuel_allocated_raw.show(o); o.push(';'); o.push('}') } }
impl Show for AirSortieModifierMetadataRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("flags="); self.flags.show(o); o.push(';'); o.push_str("feature_selector="); self.feature_selector.show(o); o.push(';'); o.push_str("callback_kind="); self.callback_kind.show(o); o.push(';'); o.push('}') } }
impl Show for AirSortieModifierRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("scope="); self.scope.show(o); o.push(';'); o.push_str("subject="); self.subject.show(o); o.push(';'); o.push_str("region="); self.region.show(o); o.push(';'); o.push_str("raw="); self.raw.show(o); o.push(';'); o.push('}') } }
impl Show for AirSortieSpecialBaseRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("base="); self.base.show(o); o.push(';'); o.push_str("rocket_slots="); self.rocket_slots.show(o); o.push(';'); o.push_str("carrier_stance="); self.carrier_stance.show(o); o.push(';'); o.push_str("leader_modifier_raw="); self.leader_modifier_raw.show(o); o.push(';'); o.push_str("task_force_combats="); self.task_force_combats.show(o); o.push(';'); o.push_str("task_force_region="); self.task_force_region.show(o); o.push(';'); o.push('}') } }
impl Show for AirStatisticsRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("region="); self.region.show(o); o.push(';'); o.push_str("year_slot="); self.year_slot.show(o); o.push(';'); o.push_str("year_window_wrapped="); self.year_window_wrapped.show(o); o.push(';'); o.push_str("channels="); self.channels.show(o); o.push(';'); o.push('}') } }
impl Show for AirSupplySummary { fn show(&self, o: &mut String) { o.push('{'); o.push_str("severity="); self.severity.show(o); o.push(';'); o.push_str("needed="); self.needed.show(o); o.push(';'); o.push_str("supplied="); self.supplied.show(o); o.push(';'); o.push_str("deficit="); self.deficit.show(o); o.push(';'); o.push('}') } }
impl Show for AirTheatreGroupRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("id="); self.id.show(o); o.push(';'); o.push_str("theatre="); self.theatre.show(o); o.push(';'); o.push_str("ordinal="); self.ordinal.show(o); o.push(';'); o.push_str("name="); self.name.show(o); o.push(';'); o.push('}') } }
impl Show for AirTheatreMemberRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("wing="); self.wing.show(o); o.push(';'); o.push_str("group="); self.group.show(o); o.push(';'); o.push_str("ordinal="); self.ordinal.show(o); o.push(';'); o.push('}') } }
impl Show for AirTheatreRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("id="); self.id.show(o); o.push(';'); o.push_str("owner="); self.owner.show(o); o.push(';'); o.push_str("ordinal="); self.ordinal.show(o); o.push(';'); o.push_str("name="); self.name.show(o); o.push(';'); o.push('}') } }
impl Show for AirTransferInputRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("wing="); self.wing.show(o); o.push(';'); o.push_str("base="); self.base.show(o); o.push(';'); o.push_str("ordinal="); self.ordinal.show(o); o.push(';'); o.push_str("progress_raw="); self.progress_raw.show(o); o.push(';'); o.push_str("distance_raw="); self.distance_raw.show(o); o.push(';'); o.push('}') } }
impl Show for AirWingGameScoreStatsRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("id="); self.id.show(o); o.push(';'); o.push_str("planes="); self.planes.show(o); o.push(';'); o.push_str("planes_error="); self.planes_error.show(o); o.push(';'); o.push_str("stat_raw="); self.stat_raw.show(o); o.push(';'); o.push_str("stat_error="); self.stat_error.show(o); o.push(';'); o.push_str("mission_index="); self.mission_index.show(o); o.push(';'); o.push_str("mission_error="); self.mission_error.show(o); o.push(';'); o.push('}') } }
impl Show for AirWingRaidReference { fn show(&self, o: &mut String) { o.push('{'); o.push_str("raw="); self.raw.show(o); o.push(';'); o.push_str("resolves="); self.resolves.show(o); o.push(';'); o.push('}') } }
impl Show for AirWingRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("id="); self.id.show(o); o.push(';'); o.push_str("owner="); self.owner.show(o); o.push(';'); o.push_str("air_base="); self.air_base.show(o); o.push(';'); o.push_str("base_override="); self.base_override.show(o); o.push(';'); o.push_str("country_override="); self.country_override.show(o); o.push(';'); o.push_str("planes="); self.planes.show(o); o.push(';'); o.push_str("acquired_manpower="); self.acquired_manpower.show(o); o.push(';'); o.push_str("exile_country="); self.exile_country.show(o); o.push(';'); o.push_str("mission_mask="); self.mission_mask.show(o); o.push(';'); o.push_str("mission_region="); self.mission_region.show(o); o.push(';'); o.push_str("base_range_raw="); self.base_range_raw.show(o); o.push(';'); o.push_str("ace="); self.ace.show(o); o.push(';'); o.push_str("mission_active="); self.mission_active.show(o); o.push(';'); o.push_str("eligibility_veto="); self.eligibility_veto.show(o); o.push(';'); o.push_str("eligibility_counter="); self.eligibility_counter.show(o); o.push(';'); o.push_str("eligibility_limit="); self.eligibility_limit.show(o); o.push(';'); o.push_str("attached_orders_group="); self.attached_orders_group.show(o); o.push(';'); o.push_str("pool_ordinal="); self.pool_ordinal.show(o); o.push(';'); o.push_str("name="); self.name.show(o); o.push(';'); o.push_str("pool_subunit="); self.pool_subunit.show(o); o.push(';'); o.push_str("raid_reference="); self.raid_reference.show(o); o.push(';'); o.push_str("strategic_bombing_raw="); self.strategic_bombing_raw.show(o); o.push(';'); o.push_str("replacement_setting="); self.replacement_setting.show(o); o.push(';'); o.push_str("map_flags="); self.map_flags.show(o); o.push(';'); o.push_str("fuel_base_raw="); self.fuel_base_raw.show(o); o.push(';'); o.push_str("fuel_current_type="); self.fuel_current_type.show(o); o.push(';'); o.push_str("fuel_effective_aircraft="); self.fuel_effective_aircraft.show(o); o.push(';'); o.push_str("fuel_context_mode="); self.fuel_context_mode.show(o); o.push(';'); o.push_str("fuel_capacity_class="); self.fuel_capacity_class.show(o); o.push(';'); o.push_str("fuel_override_resolved="); self.fuel_override_resolved.show(o); o.push(';'); o.push('}') } }
impl Show for ArchetypeWeight { fn show(&self, o: &mut String) { o.push('{'); o.push_str("archetype_token="); self.archetype_token.show(o); o.push(';'); o.push_str("weight_raw="); self.weight_raw.show(o); o.push(';'); o.push('}') } }
impl Show for ArmyGroupMemberRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("group="); self.group.show(o); o.push(';'); o.push_str("ordinal="); self.ordinal.show(o); o.push(';'); o.push_str("child="); self.child.show(o); o.push(';'); o.push('}') } }
impl Show for ArmyIconInputRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("division="); self.division.show(o); o.push(';'); o.push_str("separate_counter="); self.separate_counter.show(o); o.push(';'); o.push_str("alternate_template="); self.alternate_template.show(o); o.push(';'); o.push('}') } }
impl Show for ArmyOrderPlanRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("owner_group="); self.owner_group.show(o); o.push(';'); o.push_str("instance="); self.instance.show(o); o.push(';'); o.push_str("front="); self.front.show(o); o.push(';'); o.push_str("front_valid="); self.front_valid.show(o); o.push(';'); o.push_str("section="); self.section.show(o); o.push(';'); o.push_str("segment_start="); self.segment_start.show(o); o.push(';'); o.push_str("segment_end="); self.segment_end.show(o); o.push(';'); o.push_str("blitz="); self.blitz.show(o); o.push(';'); o.push_str("withdraw="); self.withdraw.show(o); o.push(';'); o.push_str("fallback="); self.fallback.show(o); o.push(';'); o.push_str("virtual_order="); self.virtual_order.show(o); o.push(';'); o.push_str("has_child="); self.has_child.show(o); o.push(';'); o.push_str("owner_override="); self.owner_override.show(o); o.push(';'); o.push_str("assigned_divisions="); self.assigned_divisions.show(o); o.push(';'); o.push_str("predecessors="); self.predecessors.show(o); o.push(';'); o.push_str("successors="); self.successors.show(o); o.push(';'); o.push_str("name_prefix="); self.name_prefix.show(o); o.push(';'); o.push_str("name="); self.name.show(o); o.push(';'); o.push_str("name_first="); self.name_first.show(o); o.push(';'); o.push_str("name_second="); self.name_second.show(o); o.push(';'); o.push_str("name_unique="); self.name_unique.show(o); o.push(';'); o.push_str("name_postfix="); self.name_postfix.show(o); o.push(';'); o.push_str("child_fronts="); self.child_fronts.show(o); o.push(';'); o.push_str("invasion_transports="); self.invasion_transports.show(o); o.push(';'); o.push_str("execution="); self.execution.show(o); o.push(';'); o.push('}') } }
impl Show for ArmyOrderRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("owner_group="); self.owner_group.show(o); o.push(';'); o.push_str("instance="); self.instance.show(o); o.push(';'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("order_type="); self.order_type.show(o); o.push(';'); o.push_str("active="); self.active.show(o); o.push(';'); o.push_str("path="); self.path.show(o); o.push(';'); o.push_str("target_states="); self.target_states.show(o); o.push(';'); o.push_str("paradrop_target="); self.paradrop_target.show(o); o.push(';'); o.push('}') } }
impl Show for ArmyUpgradeDeliveryRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("army="); self.army.show(o); o.push(';'); o.push_str("ordinal="); self.ordinal.show(o); o.push(';'); o.push_str("status="); self.status.show(o); o.push(';'); o.push_str("progress_raw="); self.progress_raw.show(o); o.push(';'); o.push_str("total_progress_raw="); self.total_progress_raw.show(o); o.push(';'); o.push_str("allow_zero_entries="); self.allow_zero_entries.show(o); o.push(';'); o.push('}') } }
impl Show for ArmyUpgradeGroupRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("army="); self.army.show(o); o.push(';'); o.push_str("priority="); self.priority.show(o); o.push(';'); o.push('}') } }
impl Show for ArmyUpgradeProducedRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("army="); self.army.show(o); o.push(';'); o.push_str("delivery_ordinal="); self.delivery_ordinal.show(o); o.push(';'); o.push_str("ordinal="); self.ordinal.show(o); o.push(';'); o.push_str("equipment="); self.equipment.show(o); o.push(';'); o.push_str("amount_raw="); self.amount_raw.show(o); o.push(';'); o.push('}') } }
impl Show for ArmyUpgradeRequestRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("army="); self.army.show(o); o.push(';'); o.push_str("ordinal="); self.ordinal.show(o); o.push(';'); o.push_str("equipment="); self.equipment.show(o); o.push(';'); o.push_str("request_raw="); self.request_raw.show(o); o.push(';'); o.push_str("total_raw="); self.total_raw.show(o); o.push(';'); o.push('}') } }
impl Show for AttackStats { fn show(&self, o: &mut String) { o.push('{'); o.push_str("river="); self.river.show(o); o.push(';'); o.push_str("fort="); self.fort.show(o); o.push(';'); o.push_str("snow="); self.snow.show(o); o.push(';'); o.push_str("night="); self.night.show(o); o.push(';'); o.push('}') } }
impl Show for AttackTerrain { fn show(&self, o: &mut String) { o.push('{'); o.push_str("terrain="); self.terrain.show(o); o.push(';'); o.push_str("attack="); self.attack.show(o); o.push(';'); o.push('}') } }
impl Show for AttritionModifierBreakdownRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("accumulator="); self.accumulator.show(o); o.push(';'); o.push_str("key="); self.key.show(o); o.push(';'); o.push_str("nodes="); self.nodes.show(o); o.push(';'); o.push('}') } }
impl Show for AutonomyRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("subject="); self.subject.show(o); o.push(';'); o.push_str("score="); self.score.show(o); o.push(';'); o.push_str("lower_score="); self.lower_score.show(o); o.push(';'); o.push_str("upper_score="); self.upper_score.show(o); o.push(';'); o.push_str("last_modified_bits="); self.last_modified_bits.show(o); o.push(';'); o.push_str("state="); self.state.show(o); o.push(';'); o.push_str("previous="); self.previous.show(o); o.push(';'); o.push_str("next="); self.next.show(o); o.push(';'); o.push('}') } }
impl Show for AvailableAdvisorRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("ordinal="); self.ordinal.show(o); o.push(';'); o.push_str("character="); self.character.show(o); o.push(';'); o.push_str("idea="); self.idea.show(o); o.push(';'); o.push('}') } }
impl Show for AvailableEquipmentVariantRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("roster_kind="); self.roster_kind.show(o); o.push(';'); o.push_str("ordinal="); self.ordinal.show(o); o.push(';'); o.push_str("variant="); self.variant.show(o); o.push(';'); o.push('}') } }
impl Show for BattleSoundRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("ordinal="); self.ordinal.show(o); o.push(';'); o.push_str("center_x="); self.center_x.show(o); o.push(';'); o.push_str("center_z="); self.center_z.show(o); o.push(';'); o.push_str("radius="); self.radius.show(o); o.push(';'); o.push_str("provinces="); self.provinces.show(o); o.push(';'); o.push_str("sounding="); self.sounding.show(o); o.push(';'); o.push_str("object="); self.object.show(o); o.push(';'); o.push('}') } }
impl Show for BorderConflictRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("province="); self.province.show(o); o.push(';'); o.push_str("groups="); self.groups.show(o); o.push(';'); o.push('}') } }
impl Show for BuildingBombingDamageCause { fn show(&self, o: &mut String) { match self { Self::Unknown => o.push_str("Unknown"), Self::AirMission => o.push_str("AirMission"), Self::AirNaval => o.push_str("AirNaval"), Self::LandCombat => o.push_str("LandCombat"), Self::Scripted => o.push_str("Scripted"), Self::Weekly => o.push_str("Weekly"), Self::ProgramTeardown => o.push_str("ProgramTeardown"), Self::AbortDismantle => o.push_str("AbortDismantle") } } }
impl Show for BuildingBombingDamageRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("id="); self.id.show(o); o.push(';'); o.push_str("game_hour="); self.game_hour.show(o); o.push(';'); o.push_str("attacker="); self.attacker.show(o); o.push(';'); o.push_str("victim="); self.victim.show(o); o.push(';'); o.push_str("state="); self.state.show(o); o.push(';'); o.push_str("province="); self.province.show(o); o.push(';'); o.push_str("building_type="); self.building_type.show(o); o.push(';'); o.push_str("native_cause="); self.native_cause.show(o); o.push(';'); o.push_str("cause="); self.cause.show(o); o.push(';'); o.push_str("amount_raw="); self.amount_raw.show(o); o.push(';'); o.push_str("credited_raw="); self.credited_raw.show(o); o.push(';'); o.push('}') } }
impl Show for BuildingConstructionRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("id="); self.id.show(o); o.push(';'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("queue_ordinal="); self.queue_ordinal.show(o); o.push(';'); o.push_str("active_factories="); self.active_factories.show(o); o.push(';'); o.push_str("cost="); self.cost.show(o); o.push(';'); o.push_str("speed="); self.speed.show(o); o.push(';'); o.push_str("produced="); self.produced.show(o); o.push(';'); o.push_str("priority="); self.priority.show(o); o.push(';'); o.push_str("amount="); self.amount.show(o); o.push(';'); o.push_str("created_hour="); self.created_hour.show(o); o.push(';'); o.push_str("building_type="); self.building_type.show(o); o.push(';'); o.push_str("target_flags="); self.target_flags.show(o); o.push(';'); o.push_str("target_location="); self.target_location.show(o); o.push(';'); o.push_str("target_state="); self.target_state.show(o); o.push(';'); o.push_str("target_country="); self.target_country.show(o); o.push(';'); o.push_str("repair_levels="); self.repair_levels.show(o); o.push(';'); o.push('}') } }
impl Show for BuildingRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("location="); self.location.show(o); o.push(';'); o.push_str("building_type="); self.building_type.show(o); o.push(';'); o.push_str("ordinal="); self.ordinal.show(o); o.push(';'); o.push_str("status_flags="); self.status_flags.show(o); o.push(';'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("level="); self.level.show(o); o.push(';'); o.push_str("healthy_level="); self.healthy_level.show(o); o.push(';'); o.push_str("partial_health="); self.partial_health.show(o); o.push(';'); o.push_str("active="); self.active.show(o); o.push(';'); o.push('}') } }
impl Show for ByteRun { fn show(&self, o: &mut String) { o.push('{'); o.push_str("start="); self.start.show(o); o.push(';'); o.push_str("bytes="); self.bytes.show(o); o.push(';'); o.push('}') } }
impl Show for CachedModifier { fn show(&self, o: &mut String) { o.push('{'); o.push_str("definition="); self.definition.show(o); o.push(';'); o.push_str("value="); self.value.show(o); o.push(';'); o.push('}') } }
impl Show for CampaignRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("id="); self.id.show(o); o.push(';'); o.push_str("start="); self.start.show(o); o.push(';'); o.push('}') } }
impl Show for CapitulationRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("capitulated="); self.capitulated.show(o); o.push(';'); o.push_str("capitulated_hour="); self.capitulated_hour.show(o); o.push(';'); o.push_str("last_surrender_hour="); self.last_surrender_hour.show(o); o.push(';'); o.push_str("faction_join_hour="); self.faction_join_hour.show(o); o.push(';'); o.push_str("legitimacy_raw="); self.legitimacy_raw.show(o); o.push(';'); o.push_str("exile_army_leaders="); self.exile_army_leaders.show(o); o.push(';'); o.push_str("war_goal_recipients="); self.war_goal_recipients.show(o); o.push(';'); o.push_str("cached_held_core_weight="); self.cached_held_core_weight.show(o); o.push(';'); o.push_str("cached_total_core_weight="); self.cached_total_core_weight.show(o); o.push(';'); o.push_str("cached_held_territory_weight="); self.cached_held_territory_weight.show(o); o.push(';'); o.push_str("cached_total_territory_weight="); self.cached_total_territory_weight.show(o); o.push(';'); o.push_str("surrender_limit_modifier="); self.surrender_limit_modifier.show(o); o.push(';'); o.push_str("forced_surrender_limit_modifier="); self.forced_surrender_limit_modifier.show(o); o.push(';'); o.push_str("max_surrender_limit_offset="); self.max_surrender_limit_offset.show(o); o.push(';'); o.push_str("selected_collaboration="); self.selected_collaboration.show(o); o.push(';'); o.push('}') } }
impl Show for CapturedOperativeReferenceRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("ordinal="); self.ordinal.show(o); o.push(';'); o.push_str("operative="); self.operative.show(o); o.push(';'); o.push_str("owner="); self.owner.show(o); o.push(';'); o.push('}') } }
impl Show for CarrierAirPool { fn show(&self, o: &mut String) { o.push('{'); o.push_str("type_index="); self.type_index.show(o); o.push(';'); o.push_str("subunit_index="); self.subunit_index.show(o); o.push(';'); o.push_str("wing_start="); self.wing_start.show(o); o.push(';'); o.push_str("wing_count="); self.wing_count.show(o); o.push(';'); o.push_str("current_fuel_raw="); self.current_fuel_raw.show(o); o.push(';'); o.push_str("maximum_fuel_raw="); self.maximum_fuel_raw.show(o); o.push(';'); o.push('}') } }
impl Show for CharacterOperativeRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("character="); self.character.show(o); o.push(';'); o.push_str("reference="); self.reference.show(o); o.push(';'); o.push_str("resolved="); self.resolved.show(o); o.push(';'); o.push_str("category="); self.category.show(o); o.push(';'); o.push_str("owner="); self.owner.show(o); o.push(';'); o.push_str("skill_level="); self.skill_level.show(o); o.push(';'); o.push_str("trait_definitions="); self.trait_definitions.show(o); o.push(';'); o.push_str("codename="); self.codename.show(o); o.push(';'); o.push_str("name="); self.name.show(o); o.push(';'); o.push('}') } }
impl Show for CharacterPortrait { fn show(&self, o: &mut String) { o.push('{'); o.push_str("category="); self.category.show(o); o.push(';'); o.push_str("size="); self.size.show(o); o.push(';'); o.push_str("is_set="); self.is_set.show(o); o.push(';'); o.push_str("kind="); self.kind.show(o); o.push(';'); o.push_str("identity="); self.identity.show(o); o.push(';'); o.push('}') } }
impl Show for CharacterPortraitRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("character="); self.character.show(o); o.push(';'); o.push_str("portraits="); self.portraits.show(o); o.push(';'); o.push('}') } }
impl Show for CharacterRoleTraitRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("character="); self.character.show(o); o.push(';'); o.push_str("kind="); self.kind.show(o); o.push(';'); o.push_str("role="); self.role.show(o); o.push(';'); o.push_str("tokens="); self.tokens.show(o); o.push(';'); o.push_str("definitions="); self.definitions.show(o); o.push(';'); o.push('}') } }
impl Show for CharacterRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("id="); self.id.show(o); o.push(';'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("name_token_id="); self.name_token_id.show(o); o.push(';'); o.push_str("gender="); self.gender.show(o); o.push(';'); o.push_str("roster="); self.roster.show(o); o.push(';'); o.push_str("ordinal="); self.ordinal.show(o); o.push(';'); o.push_str("name="); self.name.show(o); o.push(';'); o.push_str("token="); self.token.show(o); o.push(';'); o.push_str("template_present="); self.template_present.show(o); o.push(';'); o.push_str("template_tag="); self.template_tag.show(o); o.push(';'); o.push_str("template_file="); self.template_file.show(o); o.push(';'); o.push_str("template_line="); self.template_line.show(o); o.push(';'); o.push_str("template_generated="); self.template_generated.show(o); o.push(';'); o.push('}') } }
impl Show for CivilianFactorySinks { fn show(&self, o: &mut String) { o.push('{'); o.push_str("projects="); self.projects.show(o); o.push(';'); o.push_str("projects_failure="); self.projects_failure.show(o); o.push(';'); o.push_str("construction="); self.construction.show(o); o.push(';'); o.push_str("construction_failure="); self.construction_failure.show(o); o.push(';'); o.push('}') } }
impl Show for ClockRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("hour="); self.hour.show(o); o.push(';'); o.push_str("play_time="); self.play_time.show(o); o.push(';'); o.push_str("play_session_started_at="); self.play_session_started_at.show(o); o.push(';'); o.push_str("seed="); self.seed.show(o); o.push(';'); o.push_str("speed="); self.speed.show(o); o.push(';'); o.push_str("debug_current_ref_id="); self.debug_current_ref_id.show(o); o.push(';'); o.push_str("unit="); self.unit.show(o); o.push(';'); o.push_str("order_index="); self.order_index.show(o); o.push(';'); o.push_str("front_index="); self.front_index.show(o); o.push(';'); o.push_str("theatre_index="); self.theatre_index.show(o); o.push(';'); o.push_str("theater_group_index="); self.theater_group_index.show(o); o.push(';'); o.push_str("military_deployment_line_index="); self.military_deployment_line_index.show(o); o.push(';'); o.push_str("military_deployment_conveyor_index="); self.military_deployment_conveyor_index.show(o); o.push(';'); o.push_str("equipment_variant_index="); self.equipment_variant_index.show(o); o.push(';'); o.push_str("country_leader_index="); self.country_leader_index.show(o); o.push(';'); o.push_str("navy_id="); self.navy_id.show(o); o.push(';'); o.push_str("land_combat_id="); self.land_combat_id.show(o); o.push(';'); o.push_str("multiplayer_random_count="); self.multiplayer_random_count.show(o); o.push(';'); o.push_str("production_sample="); self.production_sample.show(o); o.push(';'); o.push_str("construction_sample="); self.construction_sample.show(o); o.push(';'); o.push('}') } }
impl Show for CombatCommanderPortraitEntry { fn show(&self, o: &mut String) { o.push('{'); o.push_str("role="); self.role.show(o); o.push(';'); o.push_str("size="); self.size.show(o); o.push(';'); o.push_str("is_set="); self.is_set.show(o); o.push(';'); o.push_str("kind="); self.kind.show(o); o.push(';'); o.push_str("text="); self.text.show(o); o.push(';'); o.push('}') } }
impl Show for CombatCommanderPresentation { fn show(&self, o: &mut String) { o.push('{'); o.push_str("character="); self.character.show(o); o.push(';'); o.push_str("character_state="); self.character_state.show(o); o.push(';'); o.push_str("character_country="); self.character_country.show(o); o.push(';'); o.push_str("character_gender="); self.character_gender.show(o); o.push(';'); o.push_str("character_role_leader="); self.character_role_leader.show(o); o.push(';'); o.push_str("character_fallback_leader="); self.character_fallback_leader.show(o); o.push(';'); o.push_str("character_role_source="); self.character_role_source.show(o); o.push(';'); o.push_str("fallback_text="); self.fallback_text.show(o); o.push(';'); o.push_str("portraits="); self.portraits.show(o); o.push(';'); o.push_str("role_traits="); self.role_traits.show(o); o.push(';'); o.push('}') } }
impl Show for CombatCommanderSkillDefinition { fn show(&self, o: &mut String) { o.push('{'); o.push_str("present="); self.present.show(o); o.push(';'); o.push_str("valid="); self.valid.show(o); o.push(';'); o.push_str("level="); self.level.show(o); o.push(';'); o.push_str("required_experience="); self.required_experience.show(o); o.push(';'); o.push_str("category="); self.category.show(o); o.push(';'); o.push('}') } }
impl Show for CombatEngagementRefreshRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("kind="); self.kind.show(o); o.push(';'); o.push_str("target="); self.target.show(o); o.push(';'); o.push_str("side="); self.side.show(o); o.push(';'); o.push_str("viewer="); self.viewer.show(o); o.push(';'); o.push_str("triggers="); self.triggers.show(o); o.push(';'); o.push('}') } }
impl Show for CombatLogBattleCountryRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("battle="); self.battle.show(o); o.push(';'); o.push_str("side="); self.side.show(o); o.push(';'); o.push_str("ordinal="); self.ordinal.show(o); o.push(';'); o.push_str("country="); self.country.show(o); o.push(';'); o.push('}') } }
impl Show for CombatLogBattleEquipmentRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("battle="); self.battle.show(o); o.push(';'); o.push_str("side="); self.side.show(o); o.push(';'); o.push_str("kind="); self.kind.show(o); o.push(';'); o.push_str("ordinal="); self.ordinal.show(o); o.push(';'); o.push_str("variant="); self.variant.show(o); o.push(';'); o.push_str("amount_raw="); self.amount_raw.show(o); o.push(';'); o.push('}') } }
impl Show for CombatLogBattleModifierRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("battle="); self.battle.show(o); o.push(';'); o.push_str("side="); self.side.show(o); o.push(';'); o.push_str("ordinal="); self.ordinal.show(o); o.push(';'); o.push_str("modifier="); self.modifier.show(o); o.push(';'); o.push_str("hours="); self.hours.show(o); o.push(';'); o.push('}') } }
impl Show for CombatLogBattleRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("id="); self.id.show(o); o.push(';'); o.push_str("reference_count="); self.reference_count.show(o); o.push(';'); o.push_str("date="); self.date.show(o); o.push(';'); o.push_str("province="); self.province.show(o); o.push(';'); o.push_str("flags="); self.flags.show(o); o.push(';'); o.push('}') } }
impl Show for CombatLogBattleSideRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("battle="); self.battle.show(o); o.push(';'); o.push_str("side="); self.side.show(o); o.push(';'); o.push_str("manpower="); self.manpower.show(o); o.push(';'); o.push_str("air_factor_raw="); self.air_factor_raw.show(o); o.push(';'); o.push_str("leader="); self.leader.show(o); o.push(';'); o.push_str("pool_flags="); self.pool_flags.show(o); o.push(';'); o.push('}') } }
impl Show for CombatLogEnemyEquipmentRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("group="); self.group.show(o); o.push(';'); o.push_str("month="); self.month.show(o); o.push(';'); o.push_str("ordinal="); self.ordinal.show(o); o.push(';'); o.push_str("variant="); self.variant.show(o); o.push(';'); o.push_str("amount_raw="); self.amount_raw.show(o); o.push(';'); o.push('}') } }
impl Show for CombatLogEquipmentRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("group="); self.group.show(o); o.push(';'); o.push_str("kind="); self.kind.show(o); o.push(';'); o.push_str("month="); self.month.show(o); o.push(';'); o.push_str("variant="); self.variant.show(o); o.push(';'); o.push_str("date="); self.date.show(o); o.push(';'); o.push_str("amount_raw="); self.amount_raw.show(o); o.push(';'); o.push('}') } }
impl Show for CombatLogGroupRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("group="); self.group.show(o); o.push(';'); o.push_str("ordinal="); self.ordinal.show(o); o.push(';'); o.push('}') } }
impl Show for CombatLogManpowerRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("group="); self.group.show(o); o.push(';'); o.push_str("ordinal="); self.ordinal.show(o); o.push(';'); o.push_str("reason="); self.reason.show(o); o.push(';'); o.push_str("date="); self.date.show(o); o.push(';'); o.push_str("losses_0="); self.losses_0.show(o); o.push(';'); o.push_str("losses_1="); self.losses_1.show(o); o.push(';'); o.push_str("losses_2="); self.losses_2.show(o); o.push(';'); o.push('}') } }
impl Show for CombatLogMonthRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("group="); self.group.show(o); o.push(';'); o.push_str("kind="); self.kind.show(o); o.push(';'); o.push_str("ordinal="); self.ordinal.show(o); o.push(';'); o.push_str("reason="); self.reason.show(o); o.push(';'); o.push_str("date="); self.date.show(o); o.push(';'); o.push_str("allow_zero="); self.allow_zero.show(o); o.push(';'); o.push('}') } }
impl Show for CombatLogObserverRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("combat="); self.combat.show(o); o.push(';'); o.push_str("attacker="); self.attacker.show(o); o.push(';'); o.push_str("ordinal="); self.ordinal.show(o); o.push(';'); o.push_str("kind="); self.kind.show(o); o.push(';'); o.push_str("item="); self.item.show(o); o.push(';'); o.push_str("index="); self.index.show(o); o.push(';'); o.push_str("identity="); self.identity.show(o); o.push(';'); o.push_str("identity_2="); self.identity_2.show(o); o.push(';'); o.push_str("identity_3="); self.identity_3.show(o); o.push(';'); o.push_str("a="); self.a.show(o); o.push(';'); o.push_str("b="); self.b.show(o); o.push(';'); o.push_str("c="); self.c.show(o); o.push(';'); o.push_str("d="); self.d.show(o); o.push(';'); o.push_str("e="); self.e.show(o); o.push(';'); o.push('}') } }
impl Show for CombatLogReferenceRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("group="); self.group.show(o); o.push(';'); o.push_str("ordinal="); self.ordinal.show(o); o.push(';'); o.push_str("battle="); self.battle.show(o); o.push(';'); o.push_str("attacker="); self.attacker.show(o); o.push(';'); o.push('}') } }
impl Show for CombatLogStateRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("viewing_country_raw="); self.viewing_country_raw.show(o); o.push(';'); o.push_str("prune_observed="); self.prune_observed.show(o); o.push(';'); o.push('}') } }
impl Show for CombatLogTemplateRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("group="); self.group.show(o); o.push(';'); o.push_str("ordinal="); self.ordinal.show(o); o.push(';'); o.push_str("template="); self.template.show(o); o.push(';'); o.push_str("date="); self.date.show(o); o.push(';'); o.push_str("wins="); self.wins.show(o); o.push(';'); o.push_str("total="); self.total.show(o); o.push(';'); o.push('}') } }
impl Show for CombatModifierValue { fn show(&self, o: &mut String) { o.push('{'); o.push_str("id="); self.id.show(o); o.push(';'); o.push_str("value_a="); self.value_a.show(o); o.push(';'); o.push_str("value_b="); self.value_b.show(o); o.push(';'); o.push('}') } }
impl Show for CommanderAttackInputs { fn show(&self, o: &mut String) { o.push('{'); o.push_str("leader="); self.leader.show(o); o.push(';'); o.push_str("fort="); self.fort.show(o); o.push(';'); o.push_str("river="); self.river.show(o); o.push(';'); o.push_str("snow="); self.snow.show(o); o.push(';'); o.push_str("night="); self.night.show(o); o.push(';'); o.push_str("terrain="); self.terrain.show(o); o.push(';'); o.push('}') } }
impl Show for CommanderAttackStats { fn show(&self, o: &mut String) { o.push('{'); o.push_str("leader="); self.leader.show(o); o.push(';'); o.push_str("terrain="); self.terrain.show(o); o.push(';'); o.push_str("fort="); self.fort.show(o); o.push(';'); o.push_str("river="); self.river.show(o); o.push(';'); o.push_str("snow="); self.snow.show(o); o.push(';'); o.push_str("night="); self.night.show(o); o.push(';'); o.push('}') } }
impl Show for CommanderMovementStats { fn show(&self, o: &mut String) { o.push('{'); o.push_str("terrain="); self.terrain.show(o); o.push(';'); o.push('}') } }
impl Show for CompletedFocusRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("ordinal="); self.ordinal.show(o); o.push(';'); o.push_str("token="); self.token.show(o); o.push(';'); o.push('}') } }
impl Show for ConstructionCompletion { fn show(&self, o: &mut String) { o.push('{'); o.push_str("hour="); self.hour.show(o); o.push(';'); o.push_str("cancelled="); self.cancelled.show(o); o.push(';'); o.push('}') } }
impl Show for ConstructionFactoryUse { fn show(&self, o: &mut String) { o.push('{'); o.push_str("kind="); self.kind.show(o); o.push(';'); o.push_str("building_type="); self.building_type.show(o); o.push(';'); o.push_str("repairing="); self.repairing.show(o); o.push(';'); o.push_str("factories="); self.factories.show(o); o.push(';'); o.push('}') } }
impl Show for ConstructionLineOutputRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("line="); self.line.show(o); o.push(';'); o.push_str("railway="); self.railway.show(o); o.push(';'); o.push_str("construction_raw="); self.construction_raw.show(o); o.push(';'); o.push_str("repair_raw="); self.repair_raw.show(o); o.push(';'); o.push_str("bank_raw="); self.bank_raw.show(o); o.push(';'); o.push_str("instant_raw="); self.instant_raw.show(o); o.push(';'); o.push_str("carry_raw="); self.carry_raw.show(o); o.push(';'); o.push_str("ticks="); self.ticks.show(o); o.push(';'); o.push_str("repair_ticks="); self.repair_ticks.show(o); o.push(';'); o.push_str("since_hour="); self.since_hour.show(o); o.push(';'); o.push_str("observed_since_creation="); self.observed_since_creation.show(o); o.push(';'); o.push_str("linked="); self.linked.show(o); o.push(';'); o.push_str("ended="); self.ended.show(o); o.push(';'); o.push_str("exact="); self.exact.show(o); o.push(';'); o.push_str("completion="); self.completion.show(o); o.push(';'); o.push_str("count_reset="); self.count_reset.show(o); o.push(';'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("building_type="); self.building_type.show(o); o.push(';'); o.push_str("target_flags="); self.target_flags.show(o); o.push(';'); o.push_str("target_location="); self.target_location.show(o); o.push(';'); o.push_str("target_state="); self.target_state.show(o); o.push(';'); o.push_str("target_country="); self.target_country.show(o); o.push(';'); o.push_str("route_first="); self.route_first.show(o); o.push(';'); o.push_str("route_last="); self.route_last.show(o); o.push(';'); o.push_str("built_levels="); self.built_levels.show(o); o.push(';'); o.push_str("repaired_levels="); self.repaired_levels.show(o); o.push(';'); o.push('}') } }
impl Show for game_values::air_power::Contribution { fn show(&self, o: &mut String) { o.push('{'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("amount="); self.amount.show(o); o.push(';'); o.push('}') } }
impl Show for ControllerAreaNode { fn show(&self, o: &mut String) { o.push('{'); o.push_str("first_land="); self.first_land.show(o); o.push(';'); o.push_str("neighbours="); self.neighbours.show(o); o.push(';'); o.push('}') } }
impl Show for ConvoyClientRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("owner_ordinal="); self.owner_ordinal.show(o); o.push(';'); o.push_str("other_ordinal="); self.other_ordinal.show(o); o.push(';'); o.push_str("handle="); self.handle.show(o); o.push(';'); o.push_str("category="); self.category.show(o); o.push(';'); o.push_str("owner="); self.owner.show(o); o.push(';'); o.push_str("other="); self.other.show(o); o.push(';'); o.push_str("route_class="); self.route_class.show(o); o.push(';'); o.push_str("route_country="); self.route_country.show(o); o.push(';'); o.push_str("route_other="); self.route_other.show(o); o.push(';'); o.push_str("bad="); self.bad.show(o); o.push(';'); o.push_str("convoys_assigned="); self.convoys_assigned.show(o); o.push(';'); o.push_str("convoys_required="); self.convoys_required.show(o); o.push(';'); o.push_str("efficiency_a="); self.efficiency_a.show(o); o.push(';'); o.push_str("efficiency_b="); self.efficiency_b.show(o); o.push(';'); o.push_str("convoys_base="); self.convoys_base.show(o); o.push(';'); o.push('}') } }
impl Show for CoreSupplyAccessRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("owner="); self.owner.show(o); o.push(';'); o.push_str("province="); self.province.show(o); o.push(';'); o.push_str("access="); self.access.show(o); o.push(';'); o.push('}') } }
impl Show for CountryAppearanceRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("subjects="); self.subjects.show(o); o.push(';'); o.push_str("red="); self.red.show(o); o.push(';'); o.push_str("green="); self.green.show(o); o.push(';'); o.push_str("blue="); self.blue.show(o); o.push(';'); o.push_str("alpha="); self.alpha.show(o); o.push(';'); o.push_str("cosmetic_tag="); self.cosmetic_tag.show(o); o.push(';'); o.push_str("name_tag="); self.name_tag.show(o); o.push(';'); o.push_str("leader_ideology="); self.leader_ideology.show(o); o.push(';'); o.push_str("overlord="); self.overlord.show(o); o.push(';'); o.push_str("graphical_culture="); self.graphical_culture.show(o); o.push(';'); o.push_str("graphical_culture_2d="); self.graphical_culture_2d.show(o); o.push(';'); o.push_str("leader_character="); self.leader_character.show(o); o.push(';'); o.push_str("old_name="); self.old_name.show(o); o.push(';'); o.push_str("old_adjective="); self.old_adjective.show(o); o.push(';'); o.push_str("old_definite_name="); self.old_definite_name.show(o); o.push(';'); o.push_str("ui_red="); self.ui_red.show(o); o.push(';'); o.push_str("ui_green="); self.ui_green.show(o); o.push(';'); o.push_str("ui_blue="); self.ui_blue.show(o); o.push(';'); o.push_str("ui_alpha="); self.ui_alpha.show(o); o.push(';'); o.push_str("original_tag="); self.original_tag.show(o); o.push(';'); o.push_str("original_tag_reference="); self.original_tag_reference.show(o); o.push(';'); o.push_str("transport_convoys="); self.transport_convoys.show(o); o.push(';'); o.push('}') } }
impl Show for CountryAttackInputs { fn show(&self, o: &mut String) { o.push('{'); o.push_str("sample_hour="); self.sample_hour.show(o); o.push(';'); o.push_str("land_night_attack="); self.land_night_attack.show(o); o.push(';'); o.push_str("land_bunker_effectiveness_factor="); self.land_bunker_effectiveness_factor.show(o); o.push(';'); o.push('}') } }
impl Show for CountryAttackModifiers { fn show(&self, o: &mut String) { o.push('{'); o.push_str("land_night_attack="); self.land_night_attack.show(o); o.push(';'); o.push_str("land_bunker_effectiveness_factor="); self.land_bunker_effectiveness_factor.show(o); o.push(';'); o.push('}') } }
impl Show for CountryBuildingResourceRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("ordinal="); self.ordinal.show(o); o.push(';'); o.push_str("entry="); self.entry.show(o); o.push(';'); o.push_str("building="); self.building.show(o); o.push(';'); o.push_str("count="); self.count.show(o); o.push(';'); o.push_str("resource="); self.resource.show(o); o.push(';'); o.push_str("amount="); self.amount.show(o); o.push(';'); o.push('}') } }
impl Show for CountryCharacterRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("ordinal="); self.ordinal.show(o); o.push(';'); o.push_str("character="); self.character.show(o); o.push(';'); o.push('}') } }
impl Show for CountryCivilWarRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("ordinal="); self.ordinal.show(o); o.push(';'); o.push_str("target="); self.target.show(o); o.push(';'); o.push('}') } }
impl Show for CountryCollaborationRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("source="); self.source.show(o); o.push(';'); o.push_str("target="); self.target.show(o); o.push(';'); o.push_str("progress="); self.progress.show(o); o.push(';'); o.push('}') } }
impl Show for CountryCommandPowerRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("canonical_slot="); self.canonical_slot.show(o); o.push(';'); o.push_str("allocated_command_power_raw="); self.allocated_command_power_raw.show(o); o.push(';'); o.push_str("max_command_power="); self.max_command_power.show(o); o.push(';'); o.push_str("max_command_power_factor="); self.max_command_power_factor.show(o); o.push(';'); o.push_str("ace_effectiveness_factor="); self.ace_effectiveness_factor.show(o); o.push(';'); o.push_str("air_ace_bonuses_factor="); self.air_ace_bonuses_factor.show(o); o.push(';'); o.push('}') } }
impl Show for CountryCounterInputRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("sent_expeditionaries="); self.sent_expeditionaries.show(o); o.push(';'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("recruitment_modifiers="); self.recruitment_modifiers.show(o); o.push(';'); o.push_str("pride_of_the_fleet="); self.pride_of_the_fleet.show(o); o.push(';'); o.push_str("owned_state_count="); self.owned_state_count.show(o); o.push(';'); o.push_str("controlled_state_count="); self.controlled_state_count.show(o); o.push(';'); o.push_str("first_division="); self.first_division.show(o); o.push(';'); o.push_str("owned_states="); self.owned_states.show(o); o.push(';'); o.push_str("controlled_states="); self.controlled_states.show(o); o.push(';'); o.push_str("core_states="); self.core_states.show(o); o.push(';'); o.push_str("army_leaders="); self.army_leaders.show(o); o.push(';'); o.push_str("navy_leaders="); self.navy_leaders.show(o); o.push(';'); o.push_str("mio_policies="); self.mio_policies.show(o); o.push(';'); o.push_str("neighbors="); self.neighbors.show(o); o.push(';'); o.push_str("co_belligerents="); self.co_belligerents.show(o); o.push(';'); o.push_str("mines_effect_reduction="); self.mines_effect_reduction.show(o); o.push(';'); o.push_str("naval_detection="); self.naval_detection.show(o); o.push(';'); o.push_str("zero_war="); self.zero_war.show(o); o.push(';'); o.push_str("movement="); self.movement.show(o); o.push(';'); o.push_str("zero_subject="); self.zero_subject.show(o); o.push(';'); o.push_str("pride_name="); self.pride_name.show(o); o.push(';'); o.push_str("forward_visibility="); self.forward_visibility.show(o); o.push(';'); o.push_str("attack="); self.attack.show(o); o.push(';'); o.push_str("directed_wars="); self.directed_wars.show(o); o.push(';'); o.push_str("attack_modifiers="); self.attack_modifiers.show(o); o.push(';'); o.push_str("movement_modifiers="); self.movement_modifiers.show(o); o.push(';'); o.push_str("air_modifiers="); self.air_modifiers.show(o); o.push(';'); o.push_str("air_combat_modifiers_known="); self.air_combat_modifiers_known.show(o); o.push(';'); o.push_str("air_superiority_efficiency="); self.air_superiority_efficiency.show(o); o.push(';'); o.push_str("air_intercept_efficiency="); self.air_intercept_efficiency.show(o); o.push(';'); o.push_str("air_cas_efficiency="); self.air_cas_efficiency.show(o); o.push(';'); o.push_str("air_nav_efficiency="); self.air_nav_efficiency.show(o); o.push(';'); o.push_str("air_attack_factor="); self.air_attack_factor.show(o); o.push(';'); o.push_str("air_defence_factor="); self.air_defence_factor.show(o); o.push(';'); o.push_str("air_strategic_bomber_defence_factor="); self.air_strategic_bomber_defence_factor.show(o); o.push(';'); o.push_str("combat_width_factor="); self.combat_width_factor.show(o); o.push(';'); o.push('}') } }
impl Show for CountryEquipmentModuleRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("unlocked="); self.unlocked.show(o); o.push(';'); o.push_str("newest="); self.newest.show(o); o.push(';'); o.push('}') } }
impl Show for CountryExperienceGainRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("instance="); self.instance.show(o); o.push(';'); o.push_str("complete="); self.complete.show(o); o.push(';'); o.push_str("army_raw="); self.army_raw.show(o); o.push(';'); o.push_str("navy_raw="); self.navy_raw.show(o); o.push(';'); o.push_str("air_raw="); self.air_raw.show(o); o.push(';'); o.push('}') } }
impl Show for CountryExperienceRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("army_raw="); self.army_raw.show(o); o.push(';'); o.push_str("army_daily_raw="); self.army_daily_raw.show(o); o.push(';'); o.push_str("army_daily_training_raw="); self.army_daily_training_raw.show(o); o.push(';'); o.push_str("navy_raw="); self.navy_raw.show(o); o.push(';'); o.push_str("navy_daily_raw="); self.navy_daily_raw.show(o); o.push(';'); o.push_str("navy_daily_training_raw="); self.navy_daily_training_raw.show(o); o.push(';'); o.push_str("air_raw="); self.air_raw.show(o); o.push(';'); o.push_str("air_daily_raw="); self.air_daily_raw.show(o); o.push(';'); o.push_str("armies_for_training_raw="); self.armies_for_training_raw.show(o); o.push(';'); o.push('}') } }
impl Show for CountryFactoriesRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("military_levels="); self.military_levels.show(o); o.push(';'); o.push_str("military_total_raw="); self.military_total_raw.show(o); o.push(';'); o.push_str("military_controlled_raw="); self.military_controlled_raw.show(o); o.push(';'); o.push_str("military_owned_raw="); self.military_owned_raw.show(o); o.push(';'); o.push_str("military_damaged_raw="); self.military_damaged_raw.show(o); o.push(';'); o.push_str("military_used="); self.military_used.show(o); o.push(';'); o.push_str("military_unavailable="); self.military_unavailable.show(o); o.push(';'); o.push_str("military_from_subjects="); self.military_from_subjects.show(o); o.push(';'); o.push_str("military_to_overlord="); self.military_to_overlord.show(o); o.push(';'); o.push_str("military_from_others="); self.military_from_others.show(o); o.push(';'); o.push_str("military_to_others="); self.military_to_others.show(o); o.push(';'); o.push_str("naval_levels="); self.naval_levels.show(o); o.push(';'); o.push_str("naval_total_raw="); self.naval_total_raw.show(o); o.push(';'); o.push_str("naval_controlled_raw="); self.naval_controlled_raw.show(o); o.push(';'); o.push_str("naval_owned_raw="); self.naval_owned_raw.show(o); o.push(';'); o.push_str("naval_damaged_raw="); self.naval_damaged_raw.show(o); o.push(';'); o.push_str("naval_used="); self.naval_used.show(o); o.push(';'); o.push_str("naval_unavailable="); self.naval_unavailable.show(o); o.push(';'); o.push_str("naval_from_subjects="); self.naval_from_subjects.show(o); o.push(';'); o.push_str("naval_to_overlord="); self.naval_to_overlord.show(o); o.push(';'); o.push_str("naval_from_others="); self.naval_from_others.show(o); o.push(';'); o.push_str("naval_to_others="); self.naval_to_others.show(o); o.push(';'); o.push_str("civilian_levels="); self.civilian_levels.show(o); o.push(';'); o.push_str("civilian_total_raw="); self.civilian_total_raw.show(o); o.push(';'); o.push_str("civilian_controlled_raw="); self.civilian_controlled_raw.show(o); o.push(';'); o.push_str("civilian_owned_raw="); self.civilian_owned_raw.show(o); o.push(';'); o.push_str("civilian_damaged_raw="); self.civilian_damaged_raw.show(o); o.push(';'); o.push_str("civilian_used="); self.civilian_used.show(o); o.push(';'); o.push_str("civilian_unavailable="); self.civilian_unavailable.show(o); o.push(';'); o.push_str("civilian_from_subjects="); self.civilian_from_subjects.show(o); o.push(';'); o.push_str("civilian_to_overlord="); self.civilian_to_overlord.show(o); o.push(';'); o.push_str("civilian_from_others="); self.civilian_from_others.show(o); o.push(';'); o.push_str("civilian_to_others="); self.civilian_to_others.show(o); o.push(';'); o.push_str("civilian_license_exports="); self.civilian_license_exports.show(o); o.push(';'); o.push_str("civilian_trade_exports="); self.civilian_trade_exports.show(o); o.push(';'); o.push_str("consumer_goods="); self.consumer_goods.show(o); o.push(';'); o.push_str("special_projects="); self.special_projects.show(o); o.push(';'); o.push_str("license_imports="); self.license_imports.show(o); o.push(';'); o.push_str("trade_imports="); self.trade_imports.show(o); o.push(';'); o.push_str("contract_payments="); self.contract_payments.show(o); o.push(';'); o.push_str("sinks="); self.sinks.show(o); o.push(';'); o.push('}') } }
impl Show for CountryFuelConsumerRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("index="); self.index.show(o); o.push(';'); o.push_str("priority="); self.priority.show(o); o.push(';'); o.push_str("requested_raw="); self.requested_raw.show(o); o.push(';'); o.push_str("received_raw="); self.received_raw.show(o); o.push(';'); o.push('}') } }
impl Show for CountryFuelRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("current_raw="); self.current_raw.show(o); o.push(';'); o.push_str("maximum_raw="); self.maximum_raw.show(o); o.push(';'); o.push_str("gain_raw="); self.gain_raw.show(o); o.push(';'); o.push_str("cost_raw="); self.cost_raw.show(o); o.push(';'); o.push_str("gain_from_states_raw="); self.gain_from_states_raw.show(o); o.push(';'); o.push_str("lend_lease_gain_raw="); self.lend_lease_gain_raw.show(o); o.push(';'); o.push_str("lend_lease_consumption_raw="); self.lend_lease_consumption_raw.show(o); o.push(';'); o.push_str("gain_per_oil_raw="); self.gain_per_oil_raw.show(o); o.push(';'); o.push_str("history_index="); self.history_index.show(o); o.push(';'); o.push_str("remaining_hours="); self.remaining_hours.show(o); o.push(';'); o.push_str("ring_gain_raw="); self.ring_gain_raw.show(o); o.push(';'); o.push_str("ring_consumed_raw="); self.ring_consumed_raw.show(o); o.push(';'); o.push_str("ring_other_raw="); self.ring_other_raw.show(o); o.push(';'); o.push_str("ring_requested_0_raw="); self.ring_requested_0_raw.show(o); o.push(';'); o.push_str("ring_requested_1_raw="); self.ring_requested_1_raw.show(o); o.push(';'); o.push_str("ring_requested_2_raw="); self.ring_requested_2_raw.show(o); o.push(';'); o.push_str("ring_received_0_raw="); self.ring_received_0_raw.show(o); o.push(';'); o.push_str("ring_received_1_raw="); self.ring_received_1_raw.show(o); o.push(';'); o.push_str("ring_received_2_raw="); self.ring_received_2_raw.show(o); o.push(';'); o.push_str("country_instance="); self.country_instance.show(o); o.push(';'); o.push_str("awards="); self.awards.show(o); o.push(';'); o.push_str("demand="); self.demand.show(o); o.push(';'); o.push_str("award_day="); self.award_day.show(o); o.push(';'); o.push('}') } }
impl Show for CountryGameScoreInputRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("army_count="); self.army_count.show(o); o.push(';'); o.push_str("army_error="); self.army_error.show(o); o.push(';'); o.push_str("navy_count="); self.navy_count.show(o); o.push(';'); o.push_str("navy_error="); self.navy_error.show(o); o.push(';'); o.push_str("land_count="); self.land_count.show(o); o.push(';'); o.push_str("land_error="); self.land_error.show(o); o.push(';'); o.push_str("air_state="); self.air_state.show(o); o.push(';'); o.push_str("air_error="); self.air_error.show(o); o.push(';'); o.push_str("first_sites="); self.first_sites.show(o); o.push(';'); o.push_str("fleets="); self.fleets.show(o); o.push(';'); o.push('}') } }
impl Show for CountryIntelRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("owner_country="); self.owner_country.show(o); o.push(';'); o.push_str("target_index="); self.target_index.show(o); o.push(';'); o.push_str("army="); self.army.show(o); o.push(';'); o.push_str("air="); self.air.show(o); o.push(';'); o.push_str("civilian="); self.civilian.show(o); o.push(';'); o.push_str("navy="); self.navy.show(o); o.push(';'); o.push('}') } }
impl Show for CountryLeaderRoleRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("character="); self.character.show(o); o.push(';'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("ideology="); self.ideology.show(o); o.push(';'); o.push_str("current_ideology="); self.current_ideology.show(o); o.push(';'); o.push('}') } }
impl Show for CountryLinkRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("id="); self.id.show(o); o.push(';'); o.push_str("canonical_slot="); self.canonical_slot.show(o); o.push(';'); o.push('}') } }
impl Show for CountryLocalSubunitRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("token="); self.token.show(o); o.push(';'); o.push_str("requirements="); self.requirements.show(o); o.push(';'); o.push('}') } }
impl Show for CountryMarketRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("inventory="); self.inventory.show(o); o.push(';'); o.push_str("prices="); self.prices.show(o); o.push(';'); o.push_str("subsidies="); self.subsidies.show(o); o.push(';'); o.push_str("subsidy_total_raw="); self.subsidy_total_raw.show(o); o.push(';'); o.push_str("auto_accept_market_access="); self.auto_accept_market_access.show(o); o.push(';'); o.push_str("auto_send_market_access="); self.auto_send_market_access.show(o); o.push(';'); o.push_str("auto_accept_purchase="); self.auto_accept_purchase.show(o); o.push(';'); o.push('}') } }
impl Show for CountryMovementModifiers { fn show(&self, o: &mut String) { o.push('{'); o.push_str("army_speed_factor="); self.army_speed_factor.show(o); o.push(';'); o.push_str("army_armor_speed_factor="); self.army_armor_speed_factor.show(o); o.push(';'); o.push_str("attrition="); self.attrition.show(o); o.push(';'); o.push_str("winter_attrition_factor="); self.winter_attrition_factor.show(o); o.push(';'); o.push_str("heat_attrition_factor="); self.heat_attrition_factor.show(o); o.push(';'); o.push_str("out_of_supply_factor="); self.out_of_supply_factor.show(o); o.push(';'); o.push_str("special_forces_out_of_supply_factor="); self.special_forces_out_of_supply_factor.show(o); o.push(';'); o.push_str("army_attack_speed_factor="); self.army_attack_speed_factor.show(o); o.push(';'); o.push_str("army_retreat_speed_factor="); self.army_retreat_speed_factor.show(o); o.push(';'); o.push('}') } }
impl Show for CountryOccupationReserveManpowerRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("ordinal="); self.ordinal.show(o); o.push(';'); o.push_str("source_country="); self.source_country.show(o); o.push(';'); o.push_str("amount="); self.amount.show(o); o.push(';'); o.push('}') } }
impl Show for CountryOilFactorRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("factor="); self.factor.show(o); o.push(';'); o.push('}') } }
impl Show for CountryPowerChangeRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("instance="); self.instance.show(o); o.push(';'); o.push_str("sequence="); self.sequence.show(o); o.push(';'); o.push_str("epoch="); self.epoch.show(o); o.push(';'); o.push_str("hour="); self.hour.show(o); o.push(';'); o.push_str("currency="); self.currency.show(o); o.push(';'); o.push_str("operation="); self.operation.show(o); o.push(';'); o.push_str("balance_before_raw="); self.balance_before_raw.show(o); o.push(';'); o.push_str("balance_after_raw="); self.balance_after_raw.show(o); o.push(';'); o.push_str("requested_delta_raw="); self.requested_delta_raw.show(o); o.push(';'); o.push_str("cause="); self.cause.show(o); o.push(';'); o.push_str("site="); self.site.show(o); o.push(';'); o.push_str("identity="); self.identity.show(o); o.push(';'); o.push_str("realized_delta_raw="); self.realized_delta_raw.show(o); o.push(';'); o.push('}') } }
impl Show for CountryPowerDailyCostRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("instance="); self.instance.show(o); o.push(';'); o.push_str("ordinal="); self.ordinal.show(o); o.push(';'); o.push_str("epoch="); self.epoch.show(o); o.push(';'); o.push_str("day_hour="); self.day_hour.show(o); o.push(';'); o.push_str("pp_sequence="); self.pp_sequence.show(o); o.push(';'); o.push_str("component="); self.component.show(o); o.push(';'); o.push_str("cost_raw="); self.cost_raw.show(o); o.push(';'); o.push_str("cause="); self.cause.show(o); o.push(';'); o.push_str("site="); self.site.show(o); o.push(';'); o.push_str("identity="); self.identity.show(o); o.push(';'); o.push('}') } }
impl Show for CountryPowerDailyRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("instance="); self.instance.show(o); o.push(';'); o.push_str("epoch="); self.epoch.show(o); o.push(';'); o.push_str("day_hour="); self.day_hour.show(o); o.push(';'); o.push_str("pp_gross_gain_raw="); self.pp_gross_gain_raw.show(o); o.push(';'); o.push_str("pp_cost_raw="); self.pp_cost_raw.show(o); o.push(';'); o.push_str("pp_net_gain_raw="); self.pp_net_gain_raw.show(o); o.push(';'); o.push_str("pp_realized_delta_raw="); self.pp_realized_delta_raw.show(o); o.push(';'); o.push_str("pp_sequence="); self.pp_sequence.show(o); o.push(';'); o.push_str("cp_gain_raw="); self.cp_gain_raw.show(o); o.push(';'); o.push_str("cp_realized_delta_raw="); self.cp_realized_delta_raw.show(o); o.push(';'); o.push_str("cp_sequence="); self.cp_sequence.show(o); o.push(';'); o.push('}') } }
impl Show for CountryProductionModifiersRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("power_raw="); self.power_raw.show(o); o.push(';'); o.push_str("base_start="); self.base_start.show(o); o.push(';'); o.push_str("base_cap="); self.base_cap.show(o); o.push(';'); o.push_str("gain_raw="); self.gain_raw.show(o); o.push(';'); o.push_str("balance_raw="); self.balance_raw.show(o); o.push(';'); o.push_str("factory_speed="); self.factory_speed.show(o); o.push(';'); o.push_str("retention="); self.retention.show(o); o.push(';'); o.push_str("conversion_raw="); self.conversion_raw.show(o); o.push(';'); o.push_str("trees="); self.trees.show(o); o.push(';'); o.push('}') } }
impl Show for CountryResourceRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("resource="); self.resource.show(o); o.push(';'); o.push_str("produced="); self.produced.show(o); o.push(';'); o.push_str("adjustment="); self.adjustment.show(o); o.push(';'); o.push_str("imported="); self.imported.show(o); o.push(';'); o.push_str("used="); self.used.show(o); o.push(';'); o.push_str("special_total="); self.special_total.show(o); o.push(';'); o.push_str("production_demand="); self.production_demand.show(o); o.push(';'); o.push_str("to_export="); self.to_export.show(o); o.push(';'); o.push_str("base_export="); self.base_export.show(o); o.push(';'); o.push_str("exported="); self.exported.show(o); o.push(';'); o.push('}') } }
impl Show for CountryRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("id="); self.id.show(o); o.push(';'); o.push_str("canonical_slot="); self.canonical_slot.show(o); o.push(';'); o.push_str("tag="); self.tag.show(o); o.push(';'); o.push_str("political_power_raw="); self.political_power_raw.show(o); o.push(';'); o.push_str("command_power_raw="); self.command_power_raw.show(o); o.push(';'); o.push_str("stability_raw="); self.stability_raw.show(o); o.push(';'); o.push_str("war_support_raw="); self.war_support_raw.show(o); o.push(';'); o.push_str("convoys_raw="); self.convoys_raw.show(o); o.push(';'); o.push_str("peace_conference_participant="); self.peace_conference_participant.show(o); o.push(';'); o.push_str("manpower_residual="); self.manpower_residual.show(o); o.push(';'); o.push_str("border_land_doctrine_level="); self.border_land_doctrine_level.show(o); o.push(';'); o.push('}') } }
impl Show for CountryStabilityInputRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("recruitment_ratio="); self.recruitment_ratio.show(o); o.push(';'); o.push_str("exile_host="); self.exile_host.show(o); o.push(';'); o.push_str("exile_legitimacy="); self.exile_legitimacy.show(o); o.push(';'); o.push_str("exile_leaders="); self.exile_leaders.show(o); o.push(';'); o.push_str("exile_manpower="); self.exile_manpower.show(o); o.push(';'); o.push_str("exile_manpower_cap="); self.exile_manpower_cap.show(o); o.push(';'); o.push_str("stability_raw="); self.stability_raw.show(o); o.push(';'); o.push_str("war_support_raw="); self.war_support_raw.show(o); o.push(';'); o.push_str("at_war="); self.at_war.show(o); o.push(';'); o.push_str("offensive_war="); self.offensive_war.show(o); o.push(';'); o.push_str("defensive_war="); self.defensive_war.show(o); o.push(';'); o.push_str("ruling_party_popularity_raw="); self.ruling_party_popularity_raw.show(o); o.push(';'); o.push_str("propaganda_stability_q15="); self.propaganda_stability_q15.show(o); o.push(';'); o.push_str("coastal_protection_stability_raw="); self.coastal_protection_stability_raw.show(o); o.push(';'); o.push_str("bombing_war_support_q15="); self.bombing_war_support_q15.show(o); o.push(';'); o.push_str("heroes_war_support_q15="); self.heroes_war_support_q15.show(o); o.push(';'); o.push_str("convoys_war_support_q15="); self.convoys_war_support_q15.show(o); o.push(';'); o.push_str("propaganda_war_support_q15="); self.propaganda_war_support_q15.show(o); o.push(';'); o.push_str("interception_sum_raw="); self.interception_sum_raw.show(o); o.push(';'); o.push_str("world_tension_raw="); self.world_tension_raw.show(o); o.push(';'); o.push_str("base_stability_war_factor="); self.base_stability_war_factor.show(o); o.push(';'); o.push_str("base_stability_party_popularity_factor="); self.base_stability_party_popularity_factor.show(o); o.push(';'); o.push_str("min_stability="); self.min_stability.show(o); o.push(';'); o.push_str("max_stability="); self.max_stability.show(o); o.push(';'); o.push_str("war_support_offensive_war="); self.war_support_offensive_war.show(o); o.push(';'); o.push_str("war_support_defensive_war="); self.war_support_defensive_war.show(o); o.push(';'); o.push_str("war_support_tension_impact="); self.war_support_tension_impact.show(o); o.push(';'); o.push_str("min_war_support="); self.min_war_support.show(o); o.push(';'); o.push_str("max_war_support="); self.max_war_support.show(o); o.push(';'); o.push_str("interception_war_support_scale_q15="); self.interception_war_support_scale_q15.show(o); o.push(';'); o.push_str("interception_bombing_war_support_impact="); self.interception_bombing_war_support_impact.show(o); o.push(';'); o.push_str("base_max_command_power="); self.base_max_command_power.show(o); o.push(';'); o.push_str("stability_factor="); self.stability_factor.show(o); o.push(';'); o.push_str("party_popularity_stability_factor="); self.party_popularity_stability_factor.show(o); o.push(';'); o.push_str("war_stability_factor="); self.war_stability_factor.show(o); o.push(';'); o.push_str("offensive_war_stability_factor="); self.offensive_war_stability_factor.show(o); o.push(';'); o.push_str("defensive_war_stability_factor="); self.defensive_war_stability_factor.show(o); o.push(';'); o.push_str("war_support_factor="); self.war_support_factor.show(o); o.push(';'); o.push_str("stability_weekly="); self.stability_weekly.show(o); o.push(';'); o.push_str("war_support_weekly="); self.war_support_weekly.show(o); o.push(';'); o.push_str("keys="); self.keys.show(o); o.push(';'); o.push_str("children="); self.children.show(o); o.push(';'); o.push_str("language="); self.language.show(o); o.push(';'); o.push('}') } }
impl Show for CountryStabilityLineRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("line="); self.line.show(o); o.push(';'); o.push_str("key="); self.key.show(o); o.push(';'); o.push_str("kind="); self.kind.show(o); o.push(';'); o.push_str("identity="); self.identity.show(o); o.push(';'); o.push_str("identity_id="); self.identity_id.show(o); o.push(';'); o.push_str("secondary="); self.secondary.show(o); o.push(';'); o.push_str("value="); self.value.show(o); o.push(';'); o.push_str("text="); self.text.show(o); o.push(';'); o.push('}') } }
impl Show for CountryTacticUnlockRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("unlocked_tactic_ids="); self.unlocked_tactic_ids.show(o); o.push(';'); o.push('}') } }
impl Show for CountryTemplateStateRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("garrison_priority="); self.garrison_priority.show(o); o.push(';'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("selected_staff="); self.selected_staff.show(o); o.push(';'); o.push_str("next_hq_order="); self.next_hq_order.show(o); o.push(';'); o.push_str("lock_all="); self.lock_all.show(o); o.push(';'); o.push_str("garrisons="); self.garrisons.show(o); o.push(';'); o.push('}') } }
impl Show for CountryUnitBonusRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("ordinal="); self.ordinal.show(o); o.push(';'); o.push_str("source_kind="); self.source_kind.show(o); o.push(';'); o.push_str("source_id="); self.source_id.show(o); o.push(';'); o.push_str("source_number="); self.source_number.show(o); o.push(';'); o.push_str("label="); self.label.show(o); o.push(';'); o.push_str("targets="); self.targets.show(o); o.push(';'); o.push('}') } }
impl Show for CountryUnitSpeedEntryRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("key="); self.key.show(o); o.push(';'); o.push_str("entry="); self.entry.show(o); o.push(';'); o.push('}') } }
impl Show for CountryVisibilityRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("unit_modifier="); self.unit_modifier.show(o); o.push(';'); o.push('}') } }
impl Show for CountryWarRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("can_occupy_non_war="); self.can_occupy_non_war.show(o); o.push(';'); o.push_str("enemies_read="); self.enemies_read.show(o); o.push(';'); o.push_str("enemies="); self.enemies.show(o); o.push(';'); o.push_str("ordered="); self.ordered.show(o); o.push(';'); o.push('}') } }
impl Show for CountryWargoalRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("ordinal="); self.ordinal.show(o); o.push(';'); o.push_str("handle="); self.handle.show(o); o.push(';'); o.push_str("actor="); self.actor.show(o); o.push(';'); o.push_str("recipient="); self.recipient.show(o); o.push(';'); o.push_str("goal_type="); self.goal_type.show(o); o.push(';'); o.push_str("name_token="); self.name_token.show(o); o.push(';'); o.push_str("expires="); self.expires.show(o); o.push(';'); o.push('}') } }
impl Show for CryptologyRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("owner_country="); self.owner_country.show(o); o.push(';'); o.push_str("target_country="); self.target_country.show(o); o.push(';'); o.push_str("amount_raw="); self.amount_raw.show(o); o.push(';'); o.push_str("bonus_days="); self.bonus_days.show(o); o.push(';'); o.push_str("bonus_active="); self.bonus_active.show(o); o.push(';'); o.push_str("decrypting="); self.decrypting.show(o); o.push(';'); o.push_str("ordinal="); self.ordinal.show(o); o.push(';'); o.push('}') } }
impl Show for DayNightClock { fn show(&self, o: &mut String) { o.push('{'); o.push_str("local_hour="); self.local_hour.show(o); o.push(';'); o.push_str("night_factor="); self.night_factor.show(o); o.push(';'); o.push_str("source="); self.source.show(o); o.push(';'); o.push('}') } }
impl Show for DecisionCountsRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("taken="); self.taken.show(o); o.push(';'); o.push_str("re_enable="); self.re_enable.show(o); o.push(';'); o.push_str("remove="); self.remove.show(o); o.push(';'); o.push_str("timed="); self.timed.show(o); o.push(';'); o.push_str("targeted_timed="); self.targeted_timed.show(o); o.push(';'); o.push_str("targeted="); self.targeted.show(o); o.push(';'); o.push('}') } }
impl Show for DecisionRandomItemRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("ordinal="); self.ordinal.show(o); o.push(';'); o.push_str("token="); self.token.show(o); o.push(';'); o.push_str("count="); self.count.show(o); o.push(';'); o.push_str("target="); self.target.show(o); o.push(';'); o.push('}') } }
impl Show for DecisionRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("container="); self.container.show(o); o.push(';'); o.push_str("ordinal="); self.ordinal.show(o); o.push(';'); o.push_str("token="); self.token.show(o); o.push(';'); o.push_str("days="); self.days.show(o); o.push(';'); o.push_str("lifecycle="); self.lifecycle.show(o); o.push(';'); o.push_str("target_kind="); self.target_kind.show(o); o.push(';'); o.push_str("country_target="); self.country_target.show(o); o.push(';'); o.push_str("numeric_target="); self.numeric_target.show(o); o.push(';'); o.push_str("ignore="); self.ignore.show(o); o.push(';'); o.push_str("description_seed="); self.description_seed.show(o); o.push(';'); o.push('}') } }
impl Show for DeploymentConveyorRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("handle="); self.handle.show(o); o.push(';'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("ordinal="); self.ordinal.show(o); o.push(';'); o.push_str("template="); self.template.show(o); o.push(';'); o.push_str("amount="); self.amount.show(o); o.push(';'); o.push_str("location="); self.location.show(o); o.push(';'); o.push_str("priority="); self.priority.show(o); o.push(';'); o.push_str("role_token="); self.role_token.show(o); o.push(';'); o.push_str("closed="); self.closed.show(o); o.push(';'); o.push_str("name="); self.name.show(o); o.push(';'); o.push_str("exile_country="); self.exile_country.show(o); o.push(';'); o.push('}') } }
impl Show for DeploymentEquipmentRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("line="); self.line.show(o); o.push(';'); o.push_str("ordinal="); self.ordinal.show(o); o.push(';'); o.push_str("variant_handle="); self.variant_handle.show(o); o.push(';'); o.push_str("amount_raw="); self.amount_raw.show(o); o.push(';'); o.push('}') } }
impl Show for DeploymentLineRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("handle="); self.handle.show(o); o.push(';'); o.push_str("conveyor="); self.conveyor.show(o); o.push(';'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("ordinal="); self.ordinal.show(o); o.push(';'); o.push_str("name_order="); self.name_order.show(o); o.push(';'); o.push_str("amount="); self.amount.show(o); o.push(';'); o.push_str("training_raw="); self.training_raw.show(o); o.push(';'); o.push_str("max_training_raw="); self.max_training_raw.show(o); o.push(';'); o.push_str("max_manpower="); self.max_manpower.show(o); o.push(';'); o.push_str("allow_zero_entries="); self.allow_zero_entries.show(o); o.push(';'); o.push_str("equipment_allocations="); self.equipment_allocations.show(o); o.push(';'); o.push_str("distributable_priority="); self.distributable_priority.show(o); o.push(';'); o.push_str("halting_reason_present="); self.halting_reason_present.show(o); o.push(';'); o.push_str("halting_reason="); self.halting_reason.show(o); o.push(';'); o.push_str("custom_name="); self.custom_name.show(o); o.push(';'); o.push_str("custom_flag_a="); self.custom_flag_a.show(o); o.push(';'); o.push_str("custom_flag_b="); self.custom_flag_b.show(o); o.push(';'); o.push('}') } }
impl Show for DeploymentManpowerRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("line="); self.line.show(o); o.push(';'); o.push_str("side="); self.side.show(o); o.push(';'); o.push_str("ordinal="); self.ordinal.show(o); o.push(';'); o.push_str("source_country="); self.source_country.show(o); o.push(';'); o.push_str("amount="); self.amount.show(o); o.push(';'); o.push('}') } }
impl Show for DesignCountryModifierRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("modifier="); self.modifier.show(o); o.push(';'); o.push_str("value="); self.value.show(o); o.push(';'); o.push_str("failure="); self.failure.show(o); o.push(';'); o.push('}') } }
impl Show for DesignCountryTemplatesRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("uses="); self.uses.show(o); o.push(';'); o.push_str("factors="); self.factors.show(o); o.push(';'); o.push_str("equipment="); self.equipment.show(o); o.push(';'); o.push_str("failure="); self.failure.show(o); o.push(';'); o.push('}') } }
impl Show for DesignObserverContextRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("fog="); self.fog.show(o); o.push(';'); o.push('}') } }
impl Show for DesignOrganisationLivenessRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("organisation="); self.organisation.show(o); o.push(';'); o.push_str("live="); self.live.show(o); o.push(';'); o.push('}') } }
impl Show for DestroyedDivisionsRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("id="); self.id.show(o); o.push(';'); o.push_str("division="); self.division.show(o); o.push(';'); o.push_str("owner="); self.owner.show(o); o.push(';'); o.push_str("killer_country="); self.killer_country.show(o); o.push(';'); o.push_str("killer_division="); self.killer_division.show(o); o.push(';'); o.push_str("province="); self.province.show(o); o.push(';'); o.push_str("destination="); self.destination.show(o); o.push(';'); o.push_str("combats="); self.combats.show(o); o.push(';'); o.push_str("hour="); self.hour.show(o); o.push(';'); o.push_str("triggering_combat="); self.triggering_combat.show(o); o.push(';'); o.push_str("combat_province="); self.combat_province.show(o); o.push(';'); o.push('}') } }
impl Show for DiplomaticPressure { fn show(&self, o: &mut String) { o.push('{'); o.push_str("owner="); self.owner.show(o); o.push(';'); o.push_str("acceptance="); self.acceptance.show(o); o.push(';'); o.push_str("tension="); self.tension.show(o); o.push(';'); o.push('}') } }
impl Show for DirectedWars { fn show(&self, o: &mut String) { o.push('{'); o.push_str("sample_hour="); self.sample_hour.show(o); o.push(';'); o.push_str("receiver_raw_id="); self.receiver_raw_id.show(o); o.push(';'); o.push_str("receiver_slot="); self.receiver_slot.show(o); o.push(';'); o.push_str("matrix_count="); self.matrix_count.show(o); o.push(';'); o.push_str("complete_active_domain="); self.complete_active_domain.show(o); o.push(';'); o.push_str("cells="); self.cells.show(o); o.push(';'); o.push_str("refused_slots="); self.refused_slots.show(o); o.push(';'); o.push('}') } }
impl Show for DisruptedSupplyRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("province="); self.province.show(o); o.push(';'); o.push_str("node_type="); self.node_type.show(o); o.push(';'); o.push_str("value="); self.value.show(o); o.push(';'); o.push('}') } }
impl Show for DivisionAcclimatization { fn show(&self, o: &mut String) { o.push('{'); o.push_str("category="); self.category.show(o); o.push(';'); o.push_str("weight="); self.weight.show(o); o.push(';'); o.push('}') } }
impl Show for DivisionAttackInputs { fn show(&self, o: &mut String) { o.push('{'); o.push_str("sample_hour="); self.sample_hour.show(o); o.push(';'); o.push_str("template="); self.template.show(o); o.push(';'); o.push_str("stats="); self.stats.show(o); o.push(';'); o.push_str("terrain="); self.terrain.show(o); o.push(';'); o.push_str("acclimatization="); self.acclimatization.show(o); o.push(';'); o.push('}') } }
impl Show for DivisionAttackStats { fn show(&self, o: &mut String) { o.push('{'); o.push_str("terrain="); self.terrain.show(o); o.push(';'); o.push_str("river="); self.river.show(o); o.push(';'); o.push_str("fort="); self.fort.show(o); o.push(';'); o.push_str("snow="); self.snow.show(o); o.push(';'); o.push_str("night="); self.night.show(o); o.push(';'); o.push('}') } }
impl Show for DivisionCamouflage { fn show(&self, o: &mut String) { o.push('{'); o.push_str("category="); self.category.show(o); o.push(';'); o.push('}') } }
impl Show for DivisionCensusRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("grouped="); self.grouped.show(o); o.push(';'); o.push_str("ungrouped="); self.ungrouped.show(o); o.push(';'); o.push('}') } }
impl Show for DivisionDeletionDisposition { fn show(&self, o: &mut String) { match self { Self::Loss => o.push_str("Loss"), Self::Returned => o.push_str("Returned"), Self::Merged => o.push_str("Merged"), Self::HqTransferred => o.push_str("HqTransferred"), Self::VolunteerTransferred => o.push_str("VolunteerTransferred"), Self::ExileTransferred => o.push_str("ExileTransferred") } } }
impl Show for DivisionEquipmentDeletionRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("division_handle="); self.division_handle.show(o); o.push(';'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("expeditionary_owner="); self.expeditionary_owner.show(o); o.push(';'); o.push_str("disposition="); self.disposition.show(o); o.push(';'); o.push_str("cause="); self.cause.show(o); o.push(';'); o.push('}') } }
impl Show for DivisionEquipmentRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("division="); self.division.show(o); o.push(';'); o.push_str("template="); self.template.show(o); o.push(';'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("ordinal="); self.ordinal.show(o); o.push(';'); o.push_str("variant_handle="); self.variant_handle.show(o); o.push(';'); o.push_str("amount_raw="); self.amount_raw.show(o); o.push(';'); o.push('}') } }
impl Show for DivisionEtaInputsRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("division="); self.division.show(o); o.push(';'); o.push_str("sample_hour="); self.sample_hour.show(o); o.push(';'); o.push_str("speed_modifier="); self.speed_modifier.show(o); o.push(';'); o.push_str("speed_base="); self.speed_base.show(o); o.push(';'); o.push_str("speed_org="); self.speed_org.show(o); o.push(';'); o.push_str("speed_fuel="); self.speed_fuel.show(o); o.push(';'); o.push_str("current_speed="); self.current_speed.show(o); o.push(';'); o.push_str("terrain_speed="); self.terrain_speed.show(o); o.push(';'); o.push_str("fort_penalty="); self.fort_penalty.show(o); o.push(';'); o.push_str("snow_penalty="); self.snow_penalty.show(o); o.push(';'); o.push_str("river_adjustment="); self.river_adjustment.show(o); o.push(';'); o.push_str("river_leader="); self.river_leader.show(o); o.push(';'); o.push_str("class="); self.class.show(o); o.push(';'); o.push_str("rail_country_modifier="); self.rail_country_modifier.show(o); o.push(';'); o.push_str("rail_state_modifier="); self.rail_state_modifier.show(o); o.push(';'); o.push_str("rail_friendly_state_modifier="); self.rail_friendly_state_modifier.show(o); o.push(';'); o.push_str("leg_river_combined="); self.leg_river_combined.show(o); o.push(';'); o.push_str("leg_transport_speed="); self.leg_transport_speed.show(o); o.push(';'); o.push_str("leg_rail_speed="); self.leg_rail_speed.show(o); o.push(';'); o.push('}') } }
impl Show for DivisionHistoryRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("division="); self.division.show(o); o.push(';'); o.push_str("list="); self.list.show(o); o.push(';'); o.push_str("ordinal="); self.ordinal.show(o); o.push(';'); o.push_str("available="); self.available.show(o); o.push(';'); o.push_str("reason="); self.reason.show(o); o.push(';'); o.push_str("amount="); self.amount.show(o); o.push(';'); o.push_str("name="); self.name.show(o); o.push(';'); o.push_str("custom_name="); self.custom_name.show(o); o.push(';'); o.push_str("kind="); self.kind.show(o); o.push(';'); o.push_str("target_country="); self.target_country.show(o); o.push(';'); o.push_str("hour="); self.hour.show(o); o.push(';'); o.push_str("medal_token="); self.medal_token.show(o); o.push(';'); o.push_str("medal_definition="); self.medal_definition.show(o); o.push(';'); o.push_str("medal_enabled="); self.medal_enabled.show(o); o.push(';'); o.push_str("medal_count="); self.medal_count.show(o); o.push(';'); o.push_str("inherit="); self.inherit.show(o); o.push(';'); o.push_str("multiplier="); self.multiplier.show(o); o.push(';'); o.push_str("orders="); self.orders.show(o); o.push(';'); o.push_str("provinces="); self.provinces.show(o); o.push(';'); o.push_str("sunk_ship="); self.sunk_ship.show(o); o.push(';'); o.push('}') } }
impl Show for DivisionLandInputsRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("division="); self.division.show(o); o.push(';'); o.push_str("manpower="); self.manpower.show(o); o.push(';'); o.push_str("received_supply="); self.received_supply.show(o); o.push(';'); o.push_str("maximum_grace="); self.maximum_grace.show(o); o.push(';'); o.push_str("remaining_grace="); self.remaining_grace.show(o); o.push(';'); o.push_str("naval_transfer="); self.naval_transfer.show(o); o.push(';'); o.push('}') } }
impl Show for DivisionManpowerContributor { fn show(&self, o: &mut String) { o.push('{'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("amount="); self.amount.show(o); o.push(';'); o.push('}') } }
impl Show for DivisionModelInputRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("division="); self.division.show(o); o.push(';'); o.push_str("model_number="); self.model_number.show(o); o.push(';'); o.push_str("camouflage="); self.camouflage.show(o); o.push(';'); o.push_str("exercising="); self.exercising.show(o); o.push(';'); o.push('}') } }
impl Show for DivisionMovementRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("division="); self.division.show(o); o.push(';'); o.push_str("source="); self.source.show(o); o.push(';'); o.push_str("target="); self.target.show(o); o.push(';'); o.push_str("numerator="); self.numerator.show(o); o.push(';'); o.push_str("retreat="); self.retreat.show(o); o.push(';'); o.push_str("strategic_redeployment="); self.strategic_redeployment.show(o); o.push(';'); o.push_str("naval_transfer="); self.naval_transfer.show(o); o.push(';'); o.push_str("combat_count="); self.combat_count.show(o); o.push(';'); o.push_str("path_total="); self.path_total.show(o); o.push(';'); o.push_str("path="); self.path.show(o); o.push(';'); o.push_str("alternate_total="); self.alternate_total.show(o); o.push(';'); o.push_str("alternate_path="); self.alternate_path.show(o); o.push(';'); o.push_str("combat_role="); self.combat_role.show(o); o.push(';'); o.push_str("combat_province="); self.combat_province.show(o); o.push(';'); o.push_str("map_entity="); self.map_entity.show(o); o.push(';'); o.push_str("strategic_action="); self.strategic_action.show(o); o.push(';'); o.push_str("withdrawal="); self.withdrawal.show(o); o.push(';'); o.push_str("movement_priority="); self.movement_priority.show(o); o.push(';'); o.push_str("order_transport="); self.order_transport.show(o); o.push(';'); o.push_str("combat_references="); self.combat_references.show(o); o.push(';'); o.push_str("fuel="); self.fuel.show(o); o.push(';'); o.push_str("transport_speed="); self.transport_speed.show(o); o.push(';'); o.push_str("own_base_speed="); self.own_base_speed.show(o); o.push(';'); o.push_str("queued_actions="); self.queued_actions.show(o); o.push(';'); o.push('}') } }
impl Show for DivisionMovementStats { fn show(&self, o: &mut String) { o.push('{'); o.push_str("terrain="); self.terrain.show(o); o.push(';'); o.push_str("scalars="); self.scalars.show(o); o.push(';'); o.push_str("fuel_rate="); self.fuel_rate.show(o); o.push(';'); o.push_str("air_defense="); self.air_defense.show(o); o.push(';'); o.push('}') } }
impl Show for DivisionOrderTransportInputs { fn show(&self, o: &mut String) { o.push('{'); o.push_str("naval_weight="); self.naval_weight.show(o); o.push(';'); o.push_str("paradrop_eligible="); self.paradrop_eligible.show(o); o.push(';'); o.push_str("paradrop_modifiers="); self.paradrop_modifiers.show(o); o.push(';'); o.push('}') } }
impl Show for game_values::modifier_breakdown::SourceNode { fn show(&self, o: &mut String) { o.push('{'); o.push_str("children="); self.children.show(o); o.push(';'); o.push_str("name="); self.name.show(o); o.push(';'); o.push_str("values="); self.values.show(o); o.push(';'); o.push('}') } }
impl Show for DivisionPanelSourceRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("kind="); self.kind.show(o); o.push(';'); o.push_str("owner="); self.owner.show(o); o.push(';'); o.push_str("ordinal="); self.ordinal.show(o); o.push(';'); o.push_str("node="); self.node.show(o); o.push(';'); o.push_str("reason="); self.reason.show(o); o.push(';'); o.push('}') } }
impl Show for DivisionPanelStatsRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("division="); self.division.show(o); o.push(';'); o.push_str("panel_stats="); self.panel_stats.show(o); o.push(';'); o.push_str("suppression="); self.suppression.show(o); o.push(';'); o.push_str("status_maxima="); self.status_maxima.show(o); o.push(';'); o.push('}') } }
impl Show for DivisionRetreatBanRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("division="); self.division.show(o); o.push(';'); o.push_str("owner="); self.owner.show(o); o.push(';'); o.push_str("bans="); self.bans.show(o); o.push(';'); o.push('}') } }
impl Show for DivisionRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("id="); self.id.show(o); o.push(';'); o.push_str("roster_owner="); self.roster_owner.show(o); o.push(';'); o.push_str("logical_owner="); self.logical_owner.show(o); o.push(';'); o.push_str("expeditionary_owner="); self.expeditionary_owner.show(o); o.push(';'); o.push_str("province="); self.province.show(o); o.push(';'); o.push_str("template="); self.template.show(o); o.push(';'); o.push_str("hit_points="); self.hit_points.show(o); o.push(';'); o.push_str("organisation="); self.organisation.show(o); o.push(';'); o.push_str("orders_group="); self.orders_group.show(o); o.push(';'); o.push_str("reveal_skip="); self.reveal_skip.show(o); o.push(';'); o.push_str("theatre="); self.theatre.show(o); o.push(';'); o.push('}') } }
impl Show for DivisionStatusRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("division="); self.division.show(o); o.push(';'); o.push_str("entrenchment="); self.entrenchment.show(o); o.push(';'); o.push_str("entrenchment_cap="); self.entrenchment_cap.show(o); o.push(';'); o.push_str("supply_ratio="); self.supply_ratio.show(o); o.push(';'); o.push_str("attrition_value="); self.attrition_value.show(o); o.push(';'); o.push_str("attrition_threshold="); self.attrition_threshold.show(o); o.push(';'); o.push_str("exercising="); self.exercising.show(o); o.push(';'); o.push_str("has_order="); self.has_order.show(o); o.push(';'); o.push_str("invalid_orders="); self.invalid_orders.show(o); o.push(';'); o.push_str("strength_factor="); self.strength_factor.show(o); o.push(';'); o.push_str("model_number="); self.model_number.show(o); o.push(';'); o.push_str("acclimatization_maximum="); self.acclimatization_maximum.show(o); o.push(';'); o.push_str("acclimatization="); self.acclimatization.show(o); o.push(';'); o.push_str("move_flags="); self.move_flags.show(o); o.push(';'); o.push_str("border_combat_stats="); self.border_combat_stats.show(o); o.push(';'); o.push_str("naming="); self.naming.show(o); o.push(';'); o.push_str("supply_grace_maximum="); self.supply_grace_maximum.show(o); o.push(';'); o.push_str("supply_grace_remaining="); self.supply_grace_remaining.show(o); o.push(';'); o.push_str("country_ordinal="); self.country_ordinal.show(o); o.push(';'); o.push_str("invalid_orders_reason="); self.invalid_orders_reason.show(o); o.push(';'); o.push_str("supply="); self.supply.show(o); o.push(';'); o.push_str("dig_in_factor="); self.dig_in_factor.show(o); o.push(';'); o.push_str("name="); self.name.show(o); o.push(';'); o.push_str("attack="); self.attack.show(o); o.push(';'); o.push_str("camouflage="); self.camouflage.show(o); o.push(';'); o.push_str("attack_stats="); self.attack_stats.show(o); o.push(';'); o.push_str("weather_factor="); self.weather_factor.show(o); o.push(';'); o.push_str("name_template="); self.name_template.show(o); o.push(';'); o.push_str("movement_stats="); self.movement_stats.show(o); o.push(';'); o.push_str("out_of_supply_days="); self.out_of_supply_days.show(o); o.push(';'); o.push_str("commander_modifiers="); self.commander_modifiers.show(o); o.push(';'); o.push_str("supply_ratio_exact="); self.supply_ratio_exact.show(o); o.push(';'); o.push_str("supply_grace_exact="); self.supply_grace_exact.show(o); o.push(';'); o.push_str("experience="); self.experience.show(o); o.push(';'); o.push_str("pending_template="); self.pending_template.show(o); o.push(';'); o.push_str("officer_experience="); self.officer_experience.show(o); o.push(';'); o.push_str("career_counter="); self.career_counter.show(o); o.push(';'); o.push_str("panel_source="); self.panel_source.show(o); o.push(';'); o.push_str("combat_movement="); self.combat_movement.show(o); o.push(';'); o.push_str("organisation_exact="); self.organisation_exact.show(o); o.push(';'); o.push_str("maximum_organisation_exact="); self.maximum_organisation_exact.show(o); o.push(';'); o.push_str("commander_width_factor="); self.commander_width_factor.show(o); o.push(';'); o.push('}') } }
impl Show for DivisionSupplyFooter { fn show(&self, o: &mut String) { o.push('{'); o.push_str("asked="); self.asked.show(o); o.push(';'); o.push_str("received="); self.received.show(o); o.push(';'); o.push_str("from_state="); self.from_state.show(o); o.push(';'); o.push_str("air_drops="); self.air_drops.show(o); o.push(';'); o.push_str("disruption="); self.disruption.show(o); o.push(';'); o.push_str("division_demand="); self.division_demand.show(o); o.push(';'); o.push_str("airplane_demand="); self.airplane_demand.show(o); o.push(';'); o.push_str("ship_demand="); self.ship_demand.show(o); o.push(';'); o.push_str("origins="); self.origins.show(o); o.push(';'); o.push('}') } }
impl Show for DivisionTemplateIconRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("manpower_exile="); self.manpower_exile.show(o); o.push(';'); o.push_str("template="); self.template.show(o); o.push(';'); o.push_str("base_width="); self.base_width.show(o); o.push(';'); o.push_str("priority_unit="); self.priority_unit.show(o); o.push(';'); o.push_str("priority_unit_name="); self.priority_unit_name.show(o); o.push(';'); o.push_str("custom_icon="); self.custom_icon.show(o); o.push(';'); o.push_str("custom_icon_nato="); self.custom_icon_nato.show(o); o.push(';'); o.push_str("representative="); self.representative.show(o); o.push(';'); o.push_str("representative_local="); self.representative_local.show(o); o.push(';'); o.push_str("subunits="); self.subunits.show(o); o.push(';'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("foreign_country="); self.foreign_country.show(o); o.push(';'); o.push_str("model_category="); self.model_category.show(o); o.push(';'); o.push_str("model_entity="); self.model_entity.show(o); o.push(';'); o.push_str("excluded_variants="); self.excluded_variants.show(o); o.push(';'); o.push_str("model_unreadable="); self.model_unreadable.show(o); o.push(';'); o.push_str("formation_division_count="); self.formation_division_count.show(o); o.push(';'); o.push_str("display_name="); self.display_name.show(o); o.push(';'); o.push_str("grids="); self.grids.show(o); o.push(';'); o.push_str("layout="); self.layout.show(o); o.push(';'); o.push_str("settings="); self.settings.show(o); o.push(';'); o.push_str("speed_keys="); self.speed_keys.show(o); o.push(';'); o.push('}') } }
impl Show for DoctrineCostReductionRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("slot="); self.slot.show(o); o.push(';'); o.push_str("ordinal="); self.ordinal.show(o); o.push(';'); o.push_str("uses="); self.uses.show(o); o.push(';'); o.push_str("name="); self.name.show(o); o.push(';'); o.push_str("cost_factor="); self.cost_factor.show(o); o.push(';'); o.push_str("folder="); self.folder.show(o); o.push(';'); o.push('}') } }
impl Show for DoctrineCountryRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("slot="); self.slot.show(o); o.push(';'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("expiry_events="); self.expiry_events.show(o); o.push(';'); o.push('}') } }
impl Show for DoctrineEquipmentBonusRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("slot="); self.slot.show(o); o.push(';'); o.push_str("ordinal="); self.ordinal.show(o); o.push(';'); o.push_str("id="); self.id.show(o); o.push(';'); o.push_str("index="); self.index.show(o); o.push(';'); o.push_str("equipment_bonus="); self.equipment_bonus.show(o); o.push(';'); o.push('}') } }
impl Show for DoctrineFolderRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("slot="); self.slot.show(o); o.push(';'); o.push_str("ordinal="); self.ordinal.show(o); o.push(';'); o.push_str("folder="); self.folder.show(o); o.push(';'); o.push_str("grand_doctrine="); self.grand_doctrine.show(o); o.push(';'); o.push_str("completed_subdoctrines="); self.completed_subdoctrines.show(o); o.push(';'); o.push('}') } }
impl Show for DoctrineLeaderMasteryRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("slot="); self.slot.show(o); o.push(';'); o.push_str("folder="); self.folder.show(o); o.push(';'); o.push_str("track="); self.track.show(o); o.push(';'); o.push_str("ordinal="); self.ordinal.show(o); o.push(';'); o.push_str("leader="); self.leader.show(o); o.push(';'); o.push_str("mastery="); self.mastery.show(o); o.push(';'); o.push('}') } }
impl Show for DoctrineMasteryGrantRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("slot="); self.slot.show(o); o.push(';'); o.push_str("ordinal="); self.ordinal.show(o); o.push(';'); o.push_str("name="); self.name.show(o); o.push(';'); o.push_str("relevant_tracks="); self.relevant_tracks.show(o); o.push(';'); o.push_str("daily_mastery="); self.daily_mastery.show(o); o.push(';'); o.push_str("bonus="); self.bonus.show(o); o.push(';'); o.push_str("days_at_anchor="); self.days_at_anchor.show(o); o.push(';'); o.push_str("expiry_events_at_anchor="); self.expiry_events_at_anchor.show(o); o.push(';'); o.push('}') } }
impl Show for DoctrineTrackFilter { fn show(&self, o: &mut String) { o.push('{'); o.push_str("track="); self.track.show(o); o.push(';'); o.push_str("folder="); self.folder.show(o); o.push(';'); o.push_str("grand_doctrine="); self.grand_doctrine.show(o); o.push(';'); o.push_str("sub_doctrine="); self.sub_doctrine.show(o); o.push(';'); o.push_str("track_index="); self.track_index.show(o); o.push(';'); o.push('}') } }
impl Show for DoctrineTrackRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("slot="); self.slot.show(o); o.push(';'); o.push_str("folder="); self.folder.show(o); o.push(';'); o.push_str("ordinal="); self.ordinal.show(o); o.push(';'); o.push_str("sub_doctrine="); self.sub_doctrine.show(o); o.push(';'); o.push_str("rewards="); self.rewards.show(o); o.push(';'); o.push_str("mastery="); self.mastery.show(o); o.push(';'); o.push_str("mastery_bank="); self.mastery_bank.show(o); o.push(';'); o.push_str("daily_mastery="); self.daily_mastery.show(o); o.push(';'); o.push_str("effective_daily_mastery="); self.effective_daily_mastery.show(o); o.push(';'); o.push('}') } }
impl Show for DynamicModifierRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("ordinal="); self.ordinal.show(o); o.push(';'); o.push_str("scope_country="); self.scope_country.show(o); o.push(';'); o.push_str("scope_state="); self.scope_state.show(o); o.push(';'); o.push_str("days_remaining="); self.days_remaining.show(o); o.push(';'); o.push_str("enabled="); self.enabled.show(o); o.push(';'); o.push_str("token="); self.token.show(o); o.push(';'); o.push_str("values="); self.values.show(o); o.push(';'); o.push('}') } }
impl Show for EquipmentAvailabilityRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("archetype="); self.archetype.show(o); o.push(';'); o.push_str("token="); self.token.show(o); o.push(';'); o.push_str("state="); self.state.show(o); o.push(';'); o.push('}') } }
impl Show for EquipmentDestructionCause { fn show(&self, o: &mut String) { match self { Self::Unknown => o.push_str("Unknown"), Self::LandCombat => o.push_str("LandCombat"), Self::NavalTransport => o.push_str("NavalTransport"), Self::Immediate => o.push_str("Immediate"), Self::Attrition => o.push_str("Attrition"), Self::Garrison => o.push_str("Garrison"), Self::AirNuclear => o.push_str("AirNuclear"), Self::AirAccident => o.push_str("AirAccident"), Self::AirStrategic => o.push_str("AirStrategic"), Self::AirMissionAa => o.push_str("AirMissionAa"), Self::AirLandCombatCas => o.push_str("AirLandCombatCas"), Self::AirRaid => o.push_str("AirRaid"), Self::AirNavalAa => o.push_str("AirNavalAa"), Self::DivisionDestroyed => o.push_str("DivisionDestroyed"), Self::DivisionOverrun => o.push_str("DivisionOverrun"), Self::DivisionDeleted => o.push_str("DivisionDeleted"), Self::DivisionDisbanded => o.push_str("DivisionDisbanded"), Self::DivisionCapitulation => o.push_str("DivisionCapitulation"), Self::DivisionScripted => o.push_str("DivisionScripted"), Self::DivisionTemplateRemoved => o.push_str("DivisionTemplateRemoved"), Self::ParadropDisruption => o.push_str("ParadropDisruption"), Self::DivisionMerged => o.push_str("DivisionMerged"), Self::ExileEquipment => o.push_str("ExileEquipment"), Self::VolunteerReturnEquipment => o.push_str("VolunteerReturnEquipment"), Self::CapitulationEscapeEquipment => o.push_str("CapitulationEscapeEquipment"), Self::ScriptedEquipmentFraction => o.push_str("ScriptedEquipmentFraction"), Self::ScriptedStockpileFraction => o.push_str("ScriptedStockpileFraction") } } }
impl Show for EquipmentDestructionCoverage { fn show(&self, o: &mut String) { match self { Self::Complete => o.push_str("Complete"), Self::SupplementalUnavailable => o.push_str("SupplementalUnavailable"), Self::PartialInterval => o.push_str("PartialInterval") } } }
impl Show for EquipmentDestructionRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("cause="); self.cause.show(o); o.push(';'); o.push_str("variant="); self.variant.show(o); o.push(';'); o.push_str("amount_raw="); self.amount_raw.show(o); o.push(';'); o.push_str("coverage="); self.coverage.show(o); o.push(';'); o.push_str("unavailable_reason="); self.unavailable_reason.show(o); o.push(';'); o.push('}') } }
impl Show for EventFeedCause { fn show(&self, o: &mut String) { o.push('{'); o.push_str("route="); self.route.show(o); o.push(';'); o.push_str("within="); self.within.show(o); o.push(';'); o.push_str("conference="); self.conference.show(o); o.push(';'); o.push_str("state="); self.state.show(o); o.push(';'); o.push_str("ally="); self.ally.show(o); o.push(';'); o.push_str("reason="); self.reason.show(o); o.push(';'); o.push_str("flags="); self.flags.show(o); o.push(';'); o.push('}') } }
impl Show for EventFeedCountry { fn show(&self, o: &mut String) { o.push('{'); o.push_str("reference="); self.reference.show(o); o.push(';'); o.push_str("id="); self.id.show(o); o.push(';'); o.push_str("instance="); self.instance.show(o); o.push(';'); o.push('}') } }
impl Show for EventFeedCounts { fn show(&self, o: &mut String) { o.push('{'); o.push_str("acquired="); self.acquired.show(o); o.push(';'); o.push_str("settled="); self.settled.show(o); o.push(';'); o.push_str("failed="); self.failed.show(o); o.push(';'); o.push_str("rejected="); self.rejected.show(o); o.push(';'); o.push('}') } }
impl Show for EventFeedCoverage { fn show(&self, o: &mut String) { match self { Self::Unavailable => o.push_str("Unavailable"), Self::Partial => o.push_str("Partial"), Self::Complete => o.push_str("Complete") } } }
impl Show for EventFeedEventIdentity { fn show(&self, o: &mut String) { o.push('{'); o.push_str("kind="); self.kind.show(o); o.push(';'); o.push_str("id="); self.id.show(o); o.push(';'); o.push('}') } }
impl Show for EventFeedHistoryRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("generation="); self.generation.show(o); o.push(';'); o.push_str("read_hour="); self.read_hour.show(o); o.push(';'); o.push_str("coverage="); self.coverage.show(o); o.push(';'); o.push_str("counts="); self.counts.show(o); o.push(';'); o.push_str("outstanding="); self.outstanding.show(o); o.push(';'); o.push_str("failure="); self.failure.show(o); o.push(';'); o.push_str("script_refusals="); self.script_refusals.show(o); o.push(';'); o.push_str("events="); self.events.show(o); o.push(';'); o.push_str("script_tokens="); self.script_tokens.show(o); o.push(';'); o.push_str("script_scopes="); self.script_scopes.show(o); o.push(';'); o.push_str("windows="); self.windows.show(o); o.push(';'); o.push('}') } }
impl Show for EventFeedScope { fn show(&self, o: &mut String) { o.push('{'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("random="); self.random.show(o); o.push(';'); o.push_str("bindings="); self.bindings.show(o); o.push(';'); o.push_str("state="); self.state.show(o); o.push(';'); o.push_str("references="); self.references.show(o); o.push(';'); o.push_str("strategic_region="); self.strategic_region.show(o); o.push(';'); o.push_str("combat_context_unrecorded="); self.combat_context_unrecorded.show(o); o.push(';'); o.push_str("target_storage_unrecorded="); self.target_storage_unrecorded.show(o); o.push(';'); o.push_str("tooltip_storage_unrecorded="); self.tooltip_storage_unrecorded.show(o); o.push(';'); o.push_str("country_attempted="); self.country_attempted.show(o); o.push(';'); o.push_str("country_id="); self.country_id.show(o); o.push(';'); o.push_str("country_names="); self.country_names.show(o); o.push(';'); o.push('}') } }
impl Show for EventFeedScript { fn show(&self, o: &mut String) { o.push('{'); o.push_str("token_start="); self.token_start.show(o); o.push(';'); o.push_str("token_len="); self.token_len.show(o); o.push(';'); o.push_str("scope_start="); self.scope_start.show(o); o.push(';'); o.push_str("scope_len="); self.scope_len.show(o); o.push(';'); o.push_str("native_event="); self.native_event.show(o); o.push(';'); o.push_str("instance="); self.instance.show(o); o.push(';'); o.push_str("option="); self.option.show(o); o.push(';'); o.push_str("country_target="); self.country_target.show(o); o.push(';'); o.push_str("numeric_target="); self.numeric_target.show(o); o.push(';'); o.push_str("token_unrecorded="); self.token_unrecorded.show(o); o.push(';'); o.push_str("scope_unrecorded="); self.scope_unrecorded.show(o); o.push(';'); o.push_str("change="); self.change.show(o); o.push(';'); o.push_str("lifecycle="); self.lifecycle.show(o); o.push(';'); o.push_str("days="); self.days.show(o); o.push(';'); o.push('}') } }
impl Show for EventFeedSource { fn show(&self, o: &mut String) { match self { Self::Declaration => o.push_str("Declaration"), Self::Join => o.push_str("Join"), Self::CivilWarWarTransfer => o.push_str("CivilWarWarTransfer"), Self::Annex => o.push_str("Annex"), Self::WarEnded => o.push_str("WarEnded"), Self::Release => o.push_str("Release"), Self::StateTransfer => o.push_str("StateTransfer"), Self::PeaceConference => o.push_str("PeaceConference"), Self::ScriptEvent => o.push_str("ScriptEvent"), Self::NewsEvent => o.push_str("NewsEvent"), Self::EventOption => o.push_str("EventOption"), Self::DecisionSelected => o.push_str("DecisionSelected"), Self::DecisionRemoved => o.push_str("DecisionRemoved"), Self::DecisionCancelled => o.push_str("DecisionCancelled"), Self::DecisionTimedOut => o.push_str("DecisionTimedOut"), Self::DecisionActivated => o.push_str("DecisionActivated"), Self::DecisionCompleted => o.push_str("DecisionCompleted"), Self::ScriptState => o.push_str("ScriptState"), Self::DecisionReenabled => o.push_str("DecisionReenabled"), Self::DecisionRemovalEffect => o.push_str("DecisionRemovalEffect"), Self::DecisionCancellationEffect => o.push_str("DecisionCancellationEffect"), Self::DecisionCompletionEffect => o.push_str("DecisionCompletionEffect"), Self::DecisionTimeoutEffect => o.push_str("DecisionTimeoutEffect"), Self::DecisionDurationChanged => o.push_str("DecisionDurationChanged") } } }
impl Show for EventPresentation { fn show(&self, o: &mut String) { o.push('{'); o.push_str("native_hour="); self.native_hour.show(o); o.push(';'); o.push_str("instance="); self.instance.show(o); o.push(';'); o.push_str("event_kind="); self.event_kind.show(o); o.push(';'); o.push_str("event_id="); self.event_id.show(o); o.push(';'); o.push_str("actor="); self.actor.show(o); o.push(';'); o.push_str("rebuild="); self.rebuild.show(o); o.push(';'); o.push_str("kind="); self.kind.show(o); o.push(';'); o.push_str("shown="); self.shown.show(o); o.push(';'); o.push_str("option_count="); self.option_count.show(o); o.push(';'); o.push_str("token="); self.token.show(o); o.push(';'); o.push_str("title="); self.title.show(o); o.push(';'); o.push_str("description="); self.description.show(o); o.push(';'); o.push_str("picture="); self.picture.show(o); o.push(';'); o.push_str("options="); self.options.show(o); o.push(';'); o.push('}') } }
impl Show for EventWindows { fn show(&self, o: &mut String) { o.push('{'); o.push_str("verdicts="); self.verdicts.show(o); o.push(';'); o.push_str("presentations="); self.presentations.show(o); o.push(';'); o.push_str("presentations_unrecorded="); self.presentations_unrecorded.show(o); o.push(';'); o.push('}') } }
impl Show for FacilityMapFlagRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("province="); self.province.show(o); o.push(';'); o.push_str("flag="); self.flag.show(o); o.push(';'); o.push('}') } }
impl Show for FactionAccountRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("contribution_subject_gain="); self.contribution_subject_gain.show(o); o.push(';'); o.push_str("population_growth="); self.population_growth.show(o); o.push(';'); o.push_str("account="); self.account.show(o); o.push(';'); o.push_str("kind="); self.kind.show(o); o.push(';'); o.push_str("ordinal="); self.ordinal.show(o); o.push(';'); o.push_str("statistic_raw="); self.statistic_raw.show(o); o.push(';'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("influence_numerator_raw="); self.influence_numerator_raw.show(o); o.push(';'); o.push_str("influence_denominator_raw="); self.influence_denominator_raw.show(o); o.push(';'); o.push_str("influence_refresh="); self.influence_refresh.show(o); o.push(';'); o.push_str("influence_faction="); self.influence_faction.show(o); o.push(';'); o.push_str("influence_supplied="); self.influence_supplied.show(o); o.push(';'); o.push_str("influence_total_raw="); self.influence_total_raw.show(o); o.push(';'); o.push_str("rank_derived="); self.rank_derived.show(o); o.push(';'); o.push_str("rank_faction="); self.rank_faction.show(o); o.push(';'); o.push_str("rank_input_raw="); self.rank_input_raw.show(o); o.push(';'); o.push_str("rank_input_order="); self.rank_input_order.show(o); o.push(';'); o.push_str("rank_members="); self.rank_members.show(o); o.push(';'); o.push_str("projection_numerator_raw="); self.projection_numerator_raw.show(o); o.push(';'); o.push_str("projection_denominator_raw="); self.projection_denominator_raw.show(o); o.push(';'); o.push_str("projection_refresh="); self.projection_refresh.show(o); o.push(';'); o.push_str("influence_share_raw="); self.influence_share_raw.show(o); o.push(';'); o.push_str("projection_share_raw="); self.projection_share_raw.show(o); o.push(';'); o.push_str("projection_rank="); self.projection_rank.show(o); o.push(';'); o.push_str("projection_derived="); self.projection_derived.show(o); o.push(';'); o.push_str("initiative_raw="); self.initiative_raw.show(o); o.push(';'); o.push_str("initiative_product_raw="); self.initiative_product_raw.show(o); o.push(';'); o.push_str("initiative_steps="); self.initiative_steps.show(o); o.push(';'); o.push_str("contribution_raw="); self.contribution_raw.show(o); o.push(';'); o.push_str("contribution_gain_a_raw="); self.contribution_gain_a_raw.show(o); o.push(';'); o.push_str("contribution_gain_b_raw="); self.contribution_gain_b_raw.show(o); o.push(';'); o.push_str("previous_war_score_raw="); self.previous_war_score_raw.show(o); o.push(';'); o.push_str("upgrade_groups="); self.upgrade_groups.show(o); o.push(';'); o.push_str("upgrade_tokens="); self.upgrade_tokens.show(o); o.push(';'); o.push_str("completed_goals="); self.completed_goals.show(o); o.push(';'); o.push('}') } }
impl Show for FactionAdvisorModifierRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("faction="); self.faction.show(o); o.push(';'); o.push_str("slot="); self.slot.show(o); o.push(';'); o.push_str("ordinal="); self.ordinal.show(o); o.push(';'); o.push_str("kind="); self.kind.show(o); o.push(';'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("character="); self.character.show(o); o.push(';'); o.push_str("date="); self.date.show(o); o.push(';'); o.push_str("date_present="); self.date_present.show(o); o.push(';'); o.push_str("name="); self.name.show(o); o.push(';'); o.push_str("modifier="); self.modifier.show(o); o.push(';'); o.push_str("raw="); self.raw.show(o); o.push(';'); o.push('}') } }
impl Show for FactionAdvisorRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("faction="); self.faction.show(o); o.push(';'); o.push_str("ordinal="); self.ordinal.show(o); o.push(';'); o.push_str("token="); self.token.show(o); o.push(';'); o.push('}') } }
impl Show for FactionDoctrineRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("faction="); self.faction.show(o); o.push(';'); o.push_str("ordinal="); self.ordinal.show(o); o.push(';'); o.push_str("token="); self.token.show(o); o.push(';'); o.push('}') } }
impl Show for FactionGoalEntryRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("faction="); self.faction.show(o); o.push(';'); o.push_str("kind="); self.kind.show(o); o.push(';'); o.push_str("ordinal="); self.ordinal.show(o); o.push(';'); o.push_str("token="); self.token.show(o); o.push(';'); o.push_str("status="); self.status.show(o); o.push(';'); o.push_str("progress_raw="); self.progress_raw.show(o); o.push(';'); o.push_str("active_sections="); self.active_sections.show(o); o.push(';'); o.push_str("date="); self.date.show(o); o.push(';'); o.push_str("slots="); self.slots.show(o); o.push(';'); o.push('}') } }
impl Show for FactionGoalStatusRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("faction="); self.faction.show(o); o.push(';'); o.push_str("manifest="); self.manifest.show(o); o.push(';'); o.push('}') } }
impl Show for FactionManpowerRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("faction="); self.faction.show(o); o.push(';'); o.push_str("ordinal="); self.ordinal.show(o); o.push(';'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("value="); self.value.show(o); o.push(';'); o.push('}') } }
impl Show for FactionMemberRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("faction="); self.faction.show(o); o.push(';'); o.push_str("ordinal="); self.ordinal.show(o); o.push(';'); o.push('}') } }
impl Show for FactionMinimumUpgradeRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("faction="); self.faction.show(o); o.push(';'); o.push_str("ordinal="); self.ordinal.show(o); o.push(';'); o.push_str("group="); self.group.show(o); o.push(';'); o.push_str("token="); self.token.show(o); o.push(';'); o.push('}') } }
impl Show for FactionProgramRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("faction="); self.faction.show(o); o.push(';'); o.push_str("ordinal="); self.ordinal.show(o); o.push(';'); o.push_str("reference="); self.reference.show(o); o.push(';'); o.push('}') } }
impl Show for FactionProjectionRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("faction="); self.faction.show(o); o.push(';'); o.push_str("projection_raw="); self.projection_raw.show(o); o.push(';'); o.push_str("influence_raw="); self.influence_raw.show(o); o.push(';'); o.push_str("effects_raw="); self.effects_raw.show(o); o.push(';'); o.push_str("influence_phase="); self.influence_phase.show(o); o.push(';'); o.push_str("influence_members="); self.influence_members.show(o); o.push(';'); o.push_str("influence_awards_raw="); self.influence_awards_raw.show(o); o.push(';'); o.push_str("rank_phase="); self.rank_phase.show(o); o.push(';'); o.push_str("projection_phase="); self.projection_phase.show(o); o.push(';'); o.push_str("influence_share_phase="); self.influence_share_phase.show(o); o.push(';'); o.push_str("influence_accounts="); self.influence_accounts.show(o); o.push(';'); o.push_str("rank_members="); self.rank_members.show(o); o.push(';'); o.push('}') } }
impl Show for FactionResearchRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("faction="); self.faction.show(o); o.push(';'); o.push_str("ordinal="); self.ordinal.show(o); o.push(';'); o.push_str("scientist_base_raw="); self.scientist_base_raw.show(o); o.push(';'); o.push_str("countries="); self.countries.show(o); o.push(';'); o.push_str("bonus_raw="); self.bonus_raw.show(o); o.push(';'); o.push('}') } }
impl Show for FactionResourceRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("faction="); self.faction.show(o); o.push(';'); o.push_str("ordinal="); self.ordinal.show(o); o.push(';'); o.push_str("token="); self.token.show(o); o.push(';'); o.push_str("raw="); self.raw.show(o); o.push(';'); o.push('}') } }
impl Show for FactionRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("id="); self.id.show(o); o.push(';'); o.push_str("name="); self.name.show(o); o.push(';'); o.push_str("template_token="); self.template_token.show(o); o.push(';'); o.push_str("color_red="); self.color_red.show(o); o.push(';'); o.push_str("color_green="); self.color_green.show(o); o.push(';'); o.push_str("color_blue="); self.color_blue.show(o); o.push(';'); o.push_str("color_alpha="); self.color_alpha.show(o); o.push(';'); o.push_str("color_overridden="); self.color_overridden.show(o); o.push(';'); o.push('}') } }
impl Show for FactionRuleRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("faction="); self.faction.show(o); o.push(';'); o.push_str("ordinal="); self.ordinal.show(o); o.push(';'); o.push_str("token="); self.token.show(o); o.push(';'); o.push('}') } }
impl Show for FactionTheatreRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("faction="); self.faction.show(o); o.push(';'); o.push_str("ordinal="); self.ordinal.show(o); o.push(';'); o.push_str("icon="); self.icon.show(o); o.push(';'); o.push_str("regions="); self.regions.show(o); o.push(';'); o.push_str("country_count="); self.country_count.show(o); o.push(';'); o.push_str("hidden_for="); self.hidden_for.show(o); o.push(';'); o.push_str("name="); self.name.show(o); o.push(';'); o.push_str("owner="); self.owner.show(o); o.push(';'); o.push_str("commander="); self.commander.show(o); o.push(';'); o.push_str("countries="); self.countries.show(o); o.push(';'); o.push('}') } }
impl Show for FactionUnlockRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("faction="); self.faction.show(o); o.push(';'); o.push_str("research="); self.research.show(o); o.push(';'); o.push_str("manpower="); self.manpower.show(o); o.push(';'); o.push('}') } }
impl Show for FactionVariableRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("faction="); self.faction.show(o); o.push(';'); o.push_str("ordinal="); self.ordinal.show(o); o.push(';'); o.push_str("name="); self.name.show(o); o.push(';'); o.push_str("value_raw="); self.value_raw.show(o); o.push(';'); o.push_str("seed="); self.seed.show(o); o.push(';'); o.push('}') } }
impl Show for FleetCounterInputRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("fleet="); self.fleet.show(o); o.push(';'); o.push_str("red="); self.red.show(o); o.push(';'); o.push_str("green="); self.green.show(o); o.push(';'); o.push_str("blue="); self.blue.show(o); o.push(';'); o.push_str("alpha="); self.alpha.show(o); o.push(';'); o.push_str("mission_region_count="); self.mission_region_count.show(o); o.push(';'); o.push_str("mission_regions="); self.mission_regions.show(o); o.push(';'); o.push_str("task_forces="); self.task_forces.show(o); o.push(';'); o.push('}') } }
impl Show for FleetRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("id="); self.id.show(o); o.push(';'); o.push_str("owner="); self.owner.show(o); o.push(';'); o.push_str("home_base="); self.home_base.show(o); o.push(';'); o.push_str("name="); self.name.show(o); o.push(';'); o.push_str("leader="); self.leader.show(o); o.push(';'); o.push('}') } }
impl Show for FloatingHarborDeploymentRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("ordinal="); self.ordinal.show(o); o.push(';'); o.push_str("province="); self.province.show(o); o.push(';'); o.push_str("status="); self.status.show(o); o.push(';'); o.push('}') } }
impl Show for FocusRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("tree="); self.tree.show(o); o.push(';'); o.push_str("current="); self.current.show(o); o.push(';'); o.push_str("continuous="); self.continuous.show(o); o.push(';'); o.push_str("progress="); self.progress.show(o); o.push(';'); o.push_str("paused="); self.paused.show(o); o.push(';'); o.push_str("completed_count="); self.completed_count.show(o); o.push(';'); o.push('}') } }
impl Show for ForeignHomebaseRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("ordinal="); self.ordinal.show(o); o.push(';'); o.push_str("province="); self.province.show(o); o.push(';'); o.push_str("supply="); self.supply.show(o); o.push(';'); o.push_str("start="); self.start.show(o); o.push(';'); o.push_str("penalty="); self.penalty.show(o); o.push(';'); o.push_str("added_penalty="); self.added_penalty.show(o); o.push(';'); o.push_str("duration="); self.duration.show(o); o.push(';'); o.push_str("hours="); self.hours.show(o); o.push(';'); o.push_str("decay="); self.decay.show(o); o.push(';'); o.push_str("base="); self.base.show(o); o.push(';'); o.push_str("source="); self.source.show(o); o.push(';'); o.push('}') } }
impl Show for FreshRailwayCounterEta { fn show(&self, o: &mut String) { o.push('{'); o.push_str("sample_hour="); self.sample_hour.show(o); o.push(';'); o.push_str("maximum_speed="); self.maximum_speed.show(o); o.push(';'); o.push_str("land_supply_factor="); self.land_supply_factor.show(o); o.push(';'); o.push_str("orders_group="); self.orders_group.show(o); o.push(';'); o.push('}') } }
impl Show for FreshTaskForceCounterEta { fn show(&self, o: &mut String) { o.push('{'); o.push_str("sample_hour="); self.sample_hour.show(o); o.push(';'); o.push_str("base_speed="); self.base_speed.show(o); o.push(';'); o.push_str("speed_modifier="); self.speed_modifier.show(o); o.push(';'); o.push_str("terrain_class="); self.terrain_class.show(o); o.push(';'); o.push_str("modified_range="); self.modified_range.show(o); o.push(';'); o.push_str("exiled="); self.exiled.show(o); o.push(';'); o.push_str("strategic_redeployment="); self.strategic_redeployment.show(o); o.push(';'); o.push('}') } }
impl Show for FrontRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("front="); self.front.show(o); o.push(';'); o.push_str("section_ids="); self.section_ids.show(o); o.push(';'); o.push_str("section_ends="); self.section_ends.show(o); o.push(';'); o.push_str("province_pairs="); self.province_pairs.show(o); o.push(';'); o.push('}') } }
impl Show for FuelAwardDay { fn show(&self, o: &mut String) { o.push('{'); o.push_str("country_instance="); self.country_instance.show(o); o.push(';'); o.push_str("continuity_start_hour="); self.continuity_start_hour.show(o); o.push(';'); o.push_str("last_hour="); self.last_hour.show(o); o.push(';'); o.push_str("gains_raw="); self.gains_raw.show(o); o.push(';'); o.push_str("own_gain_raw="); self.own_gain_raw.show(o); o.push(';'); o.push_str("own_gain_quantity_raw="); self.own_gain_quantity_raw.show(o); o.push(';'); o.push_str("transfers_raw="); self.transfers_raw.show(o); o.push(';'); o.push_str("consumed_raw="); self.consumed_raw.show(o); o.push(';'); o.push_str("received_raw="); self.received_raw.show(o); o.push(';'); o.push_str("recipients="); self.recipients.show(o); o.push(';'); o.push_str("reason="); self.reason.show(o); o.push(';'); o.push('}') } }
impl Show for FuelAwardDayRecipient { fn show(&self, o: &mut String) { o.push('{'); o.push_str("kind="); self.kind.show(o); o.push(';'); o.push_str("reference="); self.reference.show(o); o.push(';'); o.push_str("owner="); self.owner.show(o); o.push(';'); o.push_str("host="); self.host.show(o); o.push(';'); o.push_str("name="); self.name.show(o); o.push(';'); o.push_str("name_reason="); self.name_reason.show(o); o.push(';'); o.push_str("first_hour="); self.first_hour.show(o); o.push(';'); o.push_str("last_hour="); self.last_hour.show(o); o.push(';'); o.push_str("amount_raw="); self.amount_raw.show(o); o.push(';'); o.push('}') } }
impl Show for FuelAwardRecipientRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("kind="); self.kind.show(o); o.push(';'); o.push_str("reference="); self.reference.show(o); o.push(';'); o.push_str("occurrence="); self.occurrence.show(o); o.push(';'); o.push_str("position="); self.position.show(o); o.push(';'); o.push_str("owner="); self.owner.show(o); o.push(';'); o.push_str("host="); self.host.show(o); o.push(';'); o.push_str("name_present="); self.name_present.show(o); o.push(';'); o.push_str("name="); self.name.show(o); o.push(';'); o.push_str("name_reason="); self.name_reason.show(o); o.push(';'); o.push_str("first_offset="); self.first_offset.show(o); o.push(';'); o.push_str("last_offset="); self.last_offset.show(o); o.push(';'); o.push_str("amount_raw="); self.amount_raw.show(o); o.push(';'); o.push('}') } }
impl Show for FuelDemandContext { fn show(&self, o: &mut String) { o.push('{'); o.push_str("region="); self.region.show(o); o.push(';'); o.push_str("sums="); self.sums.show(o); o.push(';'); o.push('}') } }
impl Show for FuelDemandFleet { fn show(&self, o: &mut String) { o.push('{'); o.push_str("reference="); self.reference.show(o); o.push(';'); o.push_str("name="); self.name.show(o); o.push(';'); o.push_str("name_reason="); self.name_reason.show(o); o.push(';'); o.push('}') } }
impl Show for FuelDemandGroup { fn show(&self, o: &mut String) { o.push('{'); o.push_str("reference="); self.reference.show(o); o.push(';'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("parent="); self.parent.show(o); o.push(';'); o.push_str("army_group="); self.army_group.show(o); o.push(';'); o.push_str("name="); self.name.show(o); o.push(';'); o.push_str("name_reason="); self.name_reason.show(o); o.push(';'); o.push_str("members="); self.members.show(o); o.push(';'); o.push_str("children="); self.children.show(o); o.push(';'); o.push('}') } }
impl Show for FuelDemandPart { fn show(&self, o: &mut String) { match self { Self::Division(a) => { o.push_str("Division"); a.show(o) }, Self::Group(a) => { o.push_str("Group"); a.show(o) }, Self::Fleet(a) => { o.push_str("Fleet"); a.show(o) }, Self::TaskForce(a) => { o.push_str("TaskForce"); a.show(o) }, Self::Site(a) => { o.push_str("Site"); a.show(o) }, Self::Context(a) => { o.push_str("Context"); a.show(o) } } } }
impl Show for FuelDemandPartRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("kind="); self.kind.show(o); o.push(';'); o.push_str("ident="); self.ident.show(o); o.push(';'); o.push_str("occurrence="); self.occurrence.show(o); o.push(';'); o.push_str("position="); self.position.show(o); o.push(';'); o.push_str("part="); self.part.show(o); o.push(';'); o.push('}') } }
impl Show for FuelDemandRead { fn show(&self, o: &mut String) { o.push('{'); o.push_str("hour="); self.hour.show(o); o.push(';'); o.push_str("country_instance="); self.country_instance.show(o); o.push(';'); o.push_str("divisions="); self.divisions.show(o); o.push(';'); o.push_str("army_reason="); self.army_reason.show(o); o.push(';'); o.push_str("groups="); self.groups.show(o); o.push(';'); o.push_str("group_reason="); self.group_reason.show(o); o.push(';'); o.push_str("fleets="); self.fleets.show(o); o.push(';'); o.push_str("task_forces="); self.task_forces.show(o); o.push(';'); o.push_str("navy_reason="); self.navy_reason.show(o); o.push(';'); o.push_str("sites="); self.sites.show(o); o.push(';'); o.push_str("air_reason="); self.air_reason.show(o); o.push(';'); o.push_str("contexts="); self.contexts.show(o); o.push(';'); o.push_str("reason="); self.reason.show(o); o.push(';'); o.push('}') } }
impl Show for FuelDemandSite { fn show(&self, o: &mut String) { o.push('{'); o.push_str("list="); self.list.show(o); o.push(';'); o.push_str("ordinal="); self.ordinal.show(o); o.push(';'); o.push_str("base="); self.base.show(o); o.push(';'); o.push_str("container_owner="); self.container_owner.show(o); o.push(';'); o.push_str("capacity_raw="); self.capacity_raw.show(o); o.push(';'); o.push_str("demilitarized="); self.demilitarized.show(o); o.push(';'); o.push_str("wings="); self.wings.show(o); o.push(';'); o.push_str("reason="); self.reason.show(o); o.push(';'); o.push('}') } }
impl Show for FuelDemandUnit { fn show(&self, o: &mut String) { o.push('{'); o.push_str("reference="); self.reference.show(o); o.push(';'); o.push_str("parent="); self.parent.show(o); o.push(';'); o.push_str("ordinal="); self.ordinal.show(o); o.push(';'); o.push_str("owners="); self.owners.show(o); o.push(';'); o.push_str("rate_raw="); self.rate_raw.show(o); o.push(';'); o.push_str("reason="); self.reason.show(o); o.push(';'); o.push_str("name="); self.name.show(o); o.push(';'); o.push_str("name_reason="); self.name_reason.show(o); o.push(';'); o.push_str("group="); self.group.show(o); o.push(';'); o.push_str("group_reason="); self.group_reason.show(o); o.push(';'); o.push('}') } }
impl Show for FuelDemandWing { fn show(&self, o: &mut String) { o.push('{'); o.push_str("reference="); self.reference.show(o); o.push(';'); o.push_str("owner="); self.owner.show(o); o.push(';'); o.push_str("country_override="); self.country_override.show(o); o.push(';'); o.push_str("owner_reason="); self.owner_reason.show(o); o.push(';'); o.push_str("pool_ordinal="); self.pool_ordinal.show(o); o.push(';'); o.push_str("wing_ordinal="); self.wing_ordinal.show(o); o.push(';'); o.push_str("name="); self.name.show(o); o.push(';'); o.push_str("name_reason="); self.name_reason.show(o); o.push(';'); o.push_str("inputs="); self.inputs.show(o); o.push(';'); o.push_str("context="); self.context.show(o); o.push(';'); o.push_str("reason="); self.reason.show(o); o.push(';'); o.push('}') } }
impl Show for GameScoreAirSite { fn show(&self, o: &mut String) { o.push('{'); o.push_str("base="); self.base.show(o); o.push(';'); o.push_str("access="); self.access.show(o); o.push(';'); o.push_str("error="); self.error.show(o); o.push(';'); o.push('}') } }
impl Show for GameScoreFleetCount { fn show(&self, o: &mut String) { o.push('{'); o.push_str("fleet="); self.fleet.show(o); o.push(';'); o.push_str("task_forces="); self.task_forces.show(o); o.push(';'); o.push_str("error="); self.error.show(o); o.push(';'); o.push('}') } }
impl Show for GameScoreMultiplierRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("total_raw="); self.total_raw.show(o); o.push(';'); o.push_str("total_error="); self.total_error.show(o); o.push(';'); o.push_str("army_raw="); self.army_raw.show(o); o.push(';'); o.push_str("army_error="); self.army_error.show(o); o.push(';'); o.push_str("navy_raw="); self.navy_raw.show(o); o.push(';'); o.push_str("navy_error="); self.navy_error.show(o); o.push(';'); o.push_str("air_raw="); self.air_raw.show(o); o.push(';'); o.push_str("air_error="); self.air_error.show(o); o.push(';'); o.push_str("industry_raw="); self.industry_raw.show(o); o.push(';'); o.push_str("industry_error="); self.industry_error.show(o); o.push(';'); o.push_str("land_raw="); self.land_raw.show(o); o.push(';'); o.push_str("land_error="); self.land_error.show(o); o.push(';'); o.push('}') } }
impl Show for GarrisonEquipment { fn show(&self, o: &mut String) { o.push('{'); o.push_str("equipment_token="); self.equipment_token.show(o); o.push(';'); o.push_str("archetype_token="); self.archetype_token.show(o); o.push(';'); o.push_str("archetype_active="); self.archetype_active.show(o); o.push(';'); o.push_str("required_raw="); self.required_raw.show(o); o.push(';'); o.push_str("required_lookup_raw="); self.required_lookup_raw.show(o); o.push(';'); o.push_str("allocated_raw="); self.allocated_raw.show(o); o.push(';'); o.push_str("weight_raw="); self.weight_raw.show(o); o.push(';'); o.push('}') } }
impl Show for GarrisonEquipmentInputs { fn show(&self, o: &mut String) { o.push('{'); o.push_str("rows="); self.rows.show(o); o.push(';'); o.push_str("failure="); self.failure.show(o); o.push(';'); o.push('}') } }
impl Show for GarrisonTemplateSelection { fn show(&self, o: &mut String) { o.push('{'); o.push_str("occupied="); self.occupied.show(o); o.push(';'); o.push_str("state="); self.state.show(o); o.push(';'); o.push_str("template="); self.template.show(o); o.push(';'); o.push('}') } }
impl Show for GlobalSavedEventTargetRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("ordinal="); self.ordinal.show(o); o.push(';'); o.push_str("name="); self.name.show(o); o.push(';'); o.push_str("state="); self.state.show(o); o.push(';'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("character="); self.character.show(o); o.push(';'); o.push_str("live="); self.live.show(o); o.push(';'); o.push_str("character_leader="); self.character_leader.show(o); o.push(';'); o.push('}') } }
impl Show for GovernmentChangeRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("instance="); self.instance.show(o); o.push(';'); o.push_str("sequence="); self.sequence.show(o); o.push(';'); o.push_str("epoch="); self.epoch.show(o); o.push(';'); o.push_str("hour="); self.hour.show(o); o.push(';'); o.push_str("before_party="); self.before_party.show(o); o.push(';'); o.push_str("after_party="); self.after_party.show(o); o.push(';'); o.push_str("before_ideology="); self.before_ideology.show(o); o.push(';'); o.push_str("after_ideology="); self.after_ideology.show(o); o.push(';'); o.push_str("cause="); self.cause.show(o); o.push(';'); o.push_str("actor_country="); self.actor_country.show(o); o.push(';'); o.push_str("origin_kind="); self.origin_kind.show(o); o.push(';'); o.push_str("origin_token="); self.origin_token.show(o); o.push(';'); o.push_str("origin_key="); self.origin_key.show(o); o.push(';'); o.push_str("site="); self.site.show(o); o.push(';'); o.push('}') } }
impl Show for HiredAdvisorRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("ordinal="); self.ordinal.show(o); o.push(';'); o.push_str("character="); self.character.show(o); o.push(';'); o.push_str("idea="); self.idea.show(o); o.push(';'); o.push_str("slot="); self.slot.show(o); o.push(';'); o.push('}') } }
impl Show for HqDeployment { fn show(&self, o: &mut String) { o.push('{'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("priority="); self.priority.show(o); o.push(';'); o.push_str("allow_zero="); self.allow_zero.show(o); o.push(';'); o.push_str("assembled_manpower="); self.assembled_manpower.show(o); o.push(';'); o.push_str("requested_manpower="); self.requested_manpower.show(o); o.push(';'); o.push_str("order="); self.order.show(o); o.push(';'); o.push_str("requisitioned="); self.requisitioned.show(o); o.push(';'); o.push('}') } }
impl Show for HqEquipment { fn show(&self, o: &mut String) { o.push('{'); o.push_str("variant="); self.variant.show(o); o.push(';'); o.push_str("amount="); self.amount.show(o); o.push(';'); o.push('}') } }
impl Show for HqRequirement { fn show(&self, o: &mut String) { o.push('{'); o.push_str("token="); self.token.show(o); o.push(';'); o.push_str("amount="); self.amount.show(o); o.push(';'); o.push('}') } }
impl Show for HubMotorizationRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("owner="); self.owner.show(o); o.push(';'); o.push_str("actor="); self.actor.show(o); o.push(';'); o.push_str("node_index="); self.node_index.show(o); o.push(';'); o.push_str("map_entry_index="); self.map_entry_index.show(o); o.push(';'); o.push_str("province="); self.province.show(o); o.push(';'); o.push_str("node_type="); self.node_type.show(o); o.push(';'); o.push_str("level="); self.level.show(o); o.push(';'); o.push('}') } }
impl Show for HullVariantInputs { fn show(&self, o: &mut String) { o.push('{'); o.push_str("definition_index="); self.definition_index.show(o); o.push(';'); o.push_str("module_count="); self.module_count.show(o); o.push(';'); o.push_str("upgrade_level_sum="); self.upgrade_level_sum.show(o); o.push(';'); o.push_str("module_priority_sum="); self.module_priority_sum.show(o); o.push(';'); o.push_str("version="); self.version.show(o); o.push(';'); o.push_str("organisation_marker="); self.organisation_marker.show(o); o.push(';'); o.push('}') } }
impl Show for HumanControllerRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("count="); self.count.show(o); o.push(';'); o.push('}') } }
impl Show for IncomingDiplomaticActionRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("ordinal="); self.ordinal.show(o); o.push(';'); o.push_str("handle="); self.handle.show(o); o.push(';'); o.push_str("status="); self.status.show(o); o.push(';'); o.push_str("action_type="); self.action_type.show(o); o.push(';'); o.push_str("actor="); self.actor.show(o); o.push(';'); o.push_str("original_actor="); self.original_actor.show(o); o.push(';'); o.push_str("recipient="); self.recipient.show(o); o.push(';'); o.push_str("original_recipient="); self.original_recipient.show(o); o.push(';'); o.push_str("hour="); self.hour.show(o); o.push(';'); o.push_str("last_command_hour="); self.last_command_hour.show(o); o.push(';'); o.push('}') } }
impl Show for game_values::equipment::OrganisationBonus { fn show(&self, o: &mut String) { o.push('{'); o.push_str("key="); self.key.show(o); o.push(';'); o.push_str("value_raw="); self.value_raw.show(o); o.push(';'); o.push('}') } }
impl Show for IndustrialOrganisationDetailsRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("organisation="); self.organisation.show(o); o.push(';'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("state="); self.state.show(o); o.push(';'); o.push_str("unlocked="); self.unlocked.show(o); o.push(';'); o.push_str("queued="); self.queued.show(o); o.push(';'); o.push_str("allowed_policies="); self.allowed_policies.show(o); o.push(';'); o.push_str("tasks="); self.tasks.show(o); o.push(';'); o.push_str("variables="); self.variables.show(o); o.push(';'); o.push_str("flags="); self.flags.show(o); o.push(';'); o.push('}') } }
impl Show for IndustrialOrganisationHistoryRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("organisation="); self.organisation.show(o); o.push(';'); o.push_str("variant="); self.variant.show(o); o.push(';'); o.push_str("units="); self.units.show(o); o.push(';'); o.push_str("design_hour="); self.design_hour.show(o); o.push(';'); o.push('}') } }
impl Show for IndustrialOrganisationPoliciesRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("policies="); self.policies.show(o); o.push(';'); o.push_str("cost_modifier_raw="); self.cost_modifier_raw.show(o); o.push(';'); o.push('}') } }
impl Show for game_values::industrial_organisations::Policy { fn show(&self, o: &mut String) { o.push('{'); o.push_str("token="); self.token.show(o); o.push(';'); o.push_str("cost="); self.cost.show(o); o.push(';'); o.push_str("days="); self.days.show(o); o.push(';'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("name="); self.name.show(o); o.push(';'); o.push_str("cached_score_raw="); self.cached_score_raw.show(o); o.push(';'); o.push('}') } }
impl Show for IndustrialOrganisationRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("organisation="); self.organisation.show(o); o.push(';'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("ordinal="); self.ordinal.show(o); o.push(';'); o.push_str("owner="); self.owner.show(o); o.push(';'); o.push_str("token="); self.token.show(o); o.push(';'); o.push_str("name="); self.name.show(o); o.push(';'); o.push_str("icon="); self.icon.show(o); o.push(';'); o.push('}') } }
impl Show for game_values::industrial_organisations::State { fn show(&self, o: &mut String) { o.push('{'); o.push_str("research_bonus_raw="); self.research_bonus_raw.show(o); o.push(';'); o.push_str("task_capacity="); self.task_capacity.show(o); o.push(';'); o.push_str("research_assign_cost_raw="); self.research_assign_cost_raw.show(o); o.push(';'); o.push_str("production_assign_cost_raw="); self.production_assign_cost_raw.show(o); o.push(';'); o.push_str("design_team_change_cost="); self.design_team_change_cost.show(o); o.push(';'); o.push_str("funds_gain_factor_raw="); self.funds_gain_factor_raw.show(o); o.push(';'); o.push_str("size_cost_factor_raw="); self.size_cost_factor_raw.show(o); o.push(';'); o.push_str("funds_raw="); self.funds_raw.show(o); o.push(';'); o.push_str("size="); self.size.show(o); o.push(';'); o.push_str("points="); self.points.show(o); o.push(';'); o.push_str("upgrades="); self.upgrades.show(o); o.push(';'); o.push_str("queue_index="); self.queue_index.show(o); o.push(';'); o.push_str("policy="); self.policy.show(o); o.push(';'); o.push_str("cooldown_hour="); self.cooldown_hour.show(o); o.push(';'); o.push_str("source_location="); self.source_location.show(o); o.push(';'); o.push('}') } }
impl Show for game_values::industrial_organisations::Task { fn show(&self, o: &mut String) { o.push('{'); o.push_str("technology="); self.technology.show(o); o.push(';'); o.push_str("line="); self.line.show(o); o.push(';'); o.push('}') } }
impl Show for game_values::industrial_organisations::Variables { fn show(&self, o: &mut String) { o.push('{'); o.push_str("seed="); self.seed.show(o); o.push(';'); o.push_str("entries="); self.entries.show(o); o.push(';'); o.push('}') } }
impl Show for IntelContributionRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("owner="); self.owner.show(o); o.push(';'); o.push_str("kind="); self.kind.show(o); o.push(';'); o.push_str("pool="); self.pool.show(o); o.push(';'); o.push_str("ordinal="); self.ordinal.show(o); o.push(';'); o.push_str("target="); self.target.show(o); o.push(';'); o.push_str("civilian="); self.civilian.show(o); o.push(';'); o.push_str("army="); self.army.show(o); o.push(';'); o.push_str("navy="); self.navy.show(o); o.push(';'); o.push_str("air="); self.air.show(o); o.push(';'); o.push('}') } }
impl Show for IntelNetworkAuxiliaryRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("owner="); self.owner.show(o); o.push(';'); o.push_str("target="); self.target.show(o); o.push(';'); o.push_str("id="); self.id.show(o); o.push(';'); o.push_str("kind="); self.kind.show(o); o.push(';'); o.push_str("subnetwork="); self.subnetwork.show(o); o.push(';'); o.push_str("ordinal="); self.ordinal.show(o); o.push(';'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("count_a="); self.count_a.show(o); o.push(';'); o.push_str("count_b="); self.count_b.show(o); o.push(';'); o.push_str("count_c="); self.count_c.show(o); o.push(';'); o.push_str("first="); self.first.show(o); o.push(';'); o.push_str("second="); self.second.show(o); o.push(';'); o.push_str("third="); self.third.show(o); o.push(';'); o.push('}') } }
impl Show for IntelNetworkRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("owner_country="); self.owner_country.show(o); o.push(';'); o.push_str("target_country="); self.target_country.show(o); o.push(';'); o.push_str("state_id="); self.state_id.show(o); o.push(';'); o.push_str("strength_raw="); self.strength_raw.show(o); o.push(';'); o.push_str("subnetwork_selector="); self.subnetwork_selector.show(o); o.push(';'); o.push_str("local_strength_raw="); self.local_strength_raw.show(o); o.push(';'); o.push_str("gain_raw="); self.gain_raw.show(o); o.push(';'); o.push_str("gain_from_operatives_raw="); self.gain_from_operatives_raw.show(o); o.push(';'); o.push_str("gain_from_adjacency_raw="); self.gain_from_adjacency_raw.show(o); o.push(';'); o.push_str("local_quiet="); self.local_quiet.show(o); o.push(';'); o.push_str("gain_factor_raw="); self.gain_factor_raw.show(o); o.push(';'); o.push_str("strength_target_raw="); self.strength_target_raw.show(o); o.push(';'); o.push_str("target_from_operatives_raw="); self.target_from_operatives_raw.show(o); o.push(';'); o.push_str("target_from_counterintelligence_raw="); self.target_from_counterintelligence_raw.show(o); o.push(';'); o.push_str("subnetwork_quiet="); self.subnetwork_quiet.show(o); o.push(';'); o.push('}') } }
impl Show for IntelNetworkSummaryRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("owner_country="); self.owner_country.show(o); o.push(';'); o.push_str("target_country="); self.target_country.show(o); o.push(';'); o.push_str("ordinal="); self.ordinal.show(o); o.push(';'); o.push_str("covered_core_states="); self.covered_core_states.show(o); o.push(';'); o.push_str("covered_controlled_states="); self.covered_controlled_states.show(o); o.push(';'); o.push_str("covered_worth="); self.covered_worth.show(o); o.push(';'); o.push_str("controlled_strength_sum="); self.controlled_strength_sum.show(o); o.push(';'); o.push_str("core_strength_sum="); self.core_strength_sum.show(o); o.push(';'); o.push_str("max_state_strength="); self.max_state_strength.show(o); o.push(';'); o.push('}') } }
impl Show for IntelSourceRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("owner="); self.owner.show(o); o.push(';'); o.push_str("pool="); self.pool.show(o); o.push(';'); o.push_str("source="); self.source.show(o); o.push(';'); o.push_str("ordinal="); self.ordinal.show(o); o.push(';'); o.push_str("target="); self.target.show(o); o.push(';'); o.push_str("civilian="); self.civilian.show(o); o.push(';'); o.push_str("army="); self.army.show(o); o.push(';'); o.push_str("navy="); self.navy.show(o); o.push(';'); o.push_str("air="); self.air.show(o); o.push(';'); o.push_str("id="); self.id.show(o); o.push(';'); o.push_str("removed="); self.removed.show(o); o.push(';'); o.push_str("next_id="); self.next_id.show(o); o.push(';'); o.push_str("discriminant="); self.discriminant.show(o); o.push(';'); o.push_str("count="); self.count.show(o); o.push(';'); o.push_str("other_count="); self.other_count.show(o); o.push(';'); o.push_str("reference_country="); self.reference_country.show(o); o.push(';'); o.push_str("reference_pool="); self.reference_pool.show(o); o.push(';'); o.push('}') } }
impl Show for IntelligenceAgencyRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("upgrade_progress_raw="); self.upgrade_progress_raw.show(o); o.push(';'); o.push_str("defense_raw="); self.defense_raw.show(o); o.push(';'); o.push_str("active_count="); self.active_count.show(o); o.push(';'); o.push_str("admission_ceiling="); self.admission_ceiling.show(o); o.push(';'); o.push_str("unknown_f0="); self.unknown_f0.show(o); o.push(';'); o.push_str("name="); self.name.show(o); o.push(';'); o.push_str("created="); self.created.show(o); o.push(';'); o.push_str("upgrade_token="); self.upgrade_token.show(o); o.push(';'); o.push_str("upgrade_branch_token="); self.upgrade_branch_token.show(o); o.push(';'); o.push_str("upgrade_level="); self.upgrade_level.show(o); o.push(';'); o.push_str("upgrade_identity_status="); self.upgrade_identity_status.show(o); o.push(';'); o.push_str("upgrade_time_modifier_raw="); self.upgrade_time_modifier_raw.show(o); o.push(';'); o.push_str("upgrade_factory_use_raw="); self.upgrade_factory_use_raw.show(o); o.push(';'); o.push_str("upgrade_factories_available="); self.upgrade_factories_available.show(o); o.push(';'); o.push_str("upgrade_shared_slots="); self.upgrade_shared_slots.show(o); o.push(';'); o.push('}') } }
impl Show for InvasionPreparationRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("owner_group="); self.owner_group.show(o); o.push(';'); o.push_str("instance="); self.instance.show(o); o.push(';'); o.push_str("progress="); self.progress.show(o); o.push(';'); o.push_str("target="); self.target.show(o); o.push(';'); o.push_str("country_term="); self.country_term.show(o); o.push(';'); o.push_str("relation_term="); self.relation_term.show(o); o.push(';'); o.push_str("relation_bonus="); self.relation_bonus.show(o); o.push(';'); o.push_str("leader_term="); self.leader_term.show(o); o.push(';'); o.push_str("leader_applies="); self.leader_applies.show(o); o.push(';'); o.push_str("days_term="); self.days_term.show(o); o.push(';'); o.push_str("unit_owner="); self.unit_owner.show(o); o.push(';'); o.push_str("zero_war_present="); self.zero_war_present.show(o); o.push(';'); o.push_str("zero_war_retired="); self.zero_war_retired.show(o); o.push(';'); o.push_str("zero_co_belligerent="); self.zero_co_belligerent.show(o); o.push(';'); o.push_str("co_belligerents="); self.co_belligerents.show(o); o.push(';'); o.push('}') } }
impl Show for LandBorderWarInputs { fn show(&self, o: &mut String) { o.push('{'); o.push_str("transfer_state="); self.transfer_state.show(o); o.push(';'); o.push_str("sides="); self.sides.show(o); o.push(';'); o.push_str("combat_width="); self.combat_width.show(o); o.push(';'); o.push('}') } }
impl Show for LandBorderWarSide { fn show(&self, o: &mut String) { o.push('{'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("state="); self.state.show(o); o.push(';'); o.push_str("win_event="); self.win_event.show(o); o.push(';'); o.push_str("lose_event="); self.lose_event.show(o); o.push(';'); o.push('}') } }
impl Show for LandCombatCommanderLearningTrait { fn show(&self, o: &mut String) { o.push('{'); o.push_str("token_id="); self.token_id.show(o); o.push(';'); o.push_str("definition_ordinal="); self.definition_ordinal.show(o); o.push(';'); o.push_str("required_experience="); self.required_experience.show(o); o.push(';'); o.push_str("experience="); self.experience.show(o); o.push(';'); o.push_str("token="); self.token.show(o); o.push(';'); o.push('}') } }
impl Show for LandCombatCommanderPortraitModifier { fn show(&self, o: &mut String) { o.push('{'); o.push_str("source="); self.source.show(o); o.push(';'); o.push_str("id="); self.id.show(o); o.push(';'); o.push_str("value="); self.value.show(o); o.push(';'); o.push_str("metadata_flags="); self.metadata_flags.show(o); o.push(';'); o.push_str("category_mask="); self.category_mask.show(o); o.push(';'); o.push_str("feature_selector="); self.feature_selector.show(o); o.push(';'); o.push('}') } }
impl Show for LandCombatCommanderPortraitTooltip { fn show(&self, o: &mut String) { o.push('{'); o.push_str("source="); self.source.show(o); o.push(';'); o.push_str("bucket="); self.bucket.show(o); o.push(';'); o.push_str("key="); self.key.show(o); o.push(';'); o.push_str("text="); self.text.show(o); o.push(';'); o.push('}') } }
impl Show for LandCombatCommanderTimedTrait { fn show(&self, o: &mut String) { o.push('{'); o.push_str("token_id="); self.token_id.show(o); o.push(';'); o.push_str("definition_ordinal="); self.definition_ordinal.show(o); o.push(';'); o.push_str("remaining_days="); self.remaining_days.show(o); o.push(';'); o.push('}') } }
impl Show for LandCombatCommanderTrait { fn show(&self, o: &mut String) { o.push('{'); o.push_str("token_id="); self.token_id.show(o); o.push(';'); o.push_str("definition_ordinal="); self.definition_ordinal.show(o); o.push(';'); o.push_str("kind="); self.kind.show(o); o.push(';'); o.push_str("relevant="); self.relevant.show(o); o.push(';'); o.push_str("token="); self.token.show(o); o.push(';'); o.push('}') } }
impl Show for LandCombatDetailsRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("combat="); self.combat.show(o); o.push(';'); o.push_str("province="); self.province.show(o); o.push(';'); o.push_str("phase="); self.phase.show(o); o.push(';'); o.push_str("width_factor="); self.width_factor.show(o); o.push(';'); o.push_str("attacker_bonus="); self.attacker_bonus.show(o); o.push(';'); o.push_str("defender_bonus="); self.defender_bonus.show(o); o.push(';'); o.push_str("stored_terrain_valid="); self.stored_terrain_valid.show(o); o.push(';'); o.push_str("stored_terrain_name="); self.stored_terrain_name.show(o); o.push(';'); o.push_str("sides="); self.sides.show(o); o.push(';'); o.push_str("tactic_inputs="); self.tactic_inputs.show(o); o.push(';'); o.push_str("border_war="); self.border_war.show(o); o.push(';'); o.push_str("side_inputs="); self.side_inputs.show(o); o.push(';'); o.push('}') } }
impl Show for LandCombatDivisionModifierRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("combat="); self.combat.show(o); o.push(';'); o.push_str("side="); self.side.show(o); o.push(';'); o.push_str("ordinal="); self.ordinal.show(o); o.push(';'); o.push_str("entries="); self.entries.show(o); o.push(';'); o.push_str("division="); self.division.show(o); o.push(';'); o.push('}') } }
impl Show for LandCombatDivisionRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("combat="); self.combat.show(o); o.push(';'); o.push_str("side="); self.side.show(o); o.push(';'); o.push_str("ordinal="); self.ordinal.show(o); o.push(';'); o.push_str("role="); self.role.show(o); o.push(';'); o.push_str("province="); self.province.show(o); o.push(';'); o.push_str("division="); self.division.show(o); o.push(';'); o.push_str("commander="); self.commander.show(o); o.push(';'); o.push_str("scales="); self.scales.show(o); o.push(';'); o.push_str("context="); self.context.show(o); o.push(';'); o.push_str("width_terms="); self.width_terms.show(o); o.push(';'); o.push_str("direction_group="); self.direction_group.show(o); o.push(';'); o.push_str("exile="); self.exile.show(o); o.push(';'); o.push_str("categories="); self.categories.show(o); o.push(';'); o.push_str("reinforcement_speed="); self.reinforcement_speed.show(o); o.push(';'); o.push_str("own="); self.own.show(o); o.push(';'); o.push('}') } }
impl Show for LandCombatEdgesRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("id="); self.id.show(o); o.push(';'); o.push_str("kind="); self.kind.show(o); o.push(';'); o.push_str("hour="); self.hour.show(o); o.push(';'); o.push_str("combat="); self.combat.show(o); o.push(';'); o.push_str("division="); self.division.show(o); o.push(';'); o.push_str("side="); self.side.show(o); o.push(';'); o.push_str("manpower="); self.manpower.show(o); o.push(';'); o.push_str("casualties_before="); self.casualties_before.show(o); o.push(';'); o.push_str("casualties_after="); self.casualties_after.show(o); o.push(';'); o.push_str("withheld="); self.withheld.show(o); o.push(';'); o.push_str("pending_strength_raw="); self.pending_strength_raw.show(o); o.push(';'); o.push('}') } }
impl Show for LandCombatExileInputs { fn show(&self, o: &mut String) { o.push('{'); o.push_str("origin_type="); self.origin_type.show(o); o.push(';'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("country_fallback="); self.country_fallback.show(o); o.push(';'); o.push_str("location_cores="); self.location_cores.show(o); o.push(';'); o.push_str("occupiers="); self.occupiers.show(o); o.push(';'); o.push('}') } }
impl Show for LandCombatLearningProgress { fn show(&self, o: &mut String) { o.push('{'); o.push_str("token_id="); self.token_id.show(o); o.push(';'); o.push_str("definition_ordinal="); self.definition_ordinal.show(o); o.push(';'); o.push_str("progress="); self.progress.show(o); o.push(';'); o.push_str("token="); self.token.show(o); o.push(';'); o.push('}') } }
impl Show for LandCombatMemberValues { fn show(&self, o: &mut String) { o.push('{'); o.push_str("naming="); self.naming.show(o); o.push(';'); o.push_str("strength_combat_factor="); self.strength_combat_factor.show(o); o.push(';'); o.push_str("fuel_inputs="); self.fuel_inputs.show(o); o.push(';'); o.push_str("stat_values="); self.stat_values.show(o); o.push(';'); o.push_str("armour="); self.armour.show(o); o.push(';'); o.push_str("piercing="); self.piercing.show(o); o.push(';'); o.push_str("air_attack="); self.air_attack.show(o); o.push(';'); o.push_str("reconnaissance="); self.reconnaissance.show(o); o.push(';'); o.push_str("initiative="); self.initiative.show(o); o.push(';'); o.push_str("base_speed="); self.base_speed.show(o); o.push(';'); o.push('}') } }
impl Show for LandCombatModifierRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("combat="); self.combat.show(o); o.push(';'); o.push_str("side="); self.side.show(o); o.push(';'); o.push_str("border_values="); self.border_values.show(o); o.push(';'); o.push_str("divisions="); self.divisions.show(o); o.push(';'); o.push('}') } }
impl Show for LandCombatProgressRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("combat="); self.combat.show(o); o.push(';'); o.push_str("attacker_progress="); self.attacker_progress.show(o); o.push(';'); o.push_str("defender_progress="); self.defender_progress.show(o); o.push(';'); o.push_str("direction_attacker="); self.direction_attacker.show(o); o.push(';'); o.push_str("direction_province="); self.direction_province.show(o); o.push(';'); o.push_str("attacker_manpower_loss="); self.attacker_manpower_loss.show(o); o.push(';'); o.push_str("defender_manpower_loss="); self.defender_manpower_loss.show(o); o.push(';'); o.push_str("attacker_equipment_losses="); self.attacker_equipment_losses.show(o); o.push(';'); o.push_str("defender_equipment_losses="); self.defender_equipment_losses.show(o); o.push(';'); o.push('}') } }
impl Show for LandCombatResultsRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("id="); self.id.show(o); o.push(';'); o.push_str("combat="); self.combat.show(o); o.push(';'); o.push_str("province="); self.province.show(o); o.push(';'); o.push_str("day="); self.day.show(o); o.push(';'); o.push_str("duration="); self.duration.show(o); o.push(';'); o.push_str("end_hour="); self.end_hour.show(o); o.push(';'); o.push_str("sides="); self.sides.show(o); o.push(';'); o.push_str("winners="); self.winners.show(o); o.push(';'); o.push_str("border_war="); self.border_war.show(o); o.push(';'); o.push_str("border_end_flags="); self.border_end_flags.show(o); o.push(';'); o.push_str("border_terminating="); self.border_terminating.show(o); o.push(';'); o.push_str("on_action_winners="); self.on_action_winners.show(o); o.push(';'); o.push_str("history_countries="); self.history_countries.show(o); o.push(';'); o.push_str("history_tags="); self.history_tags.show(o); o.push(';'); o.push_str("losses="); self.losses.show(o); o.push(';'); o.push_str("observers="); self.observers.show(o); o.push(';'); o.push('}') } }
impl Show for LandCombatRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("id="); self.id.show(o); o.push(';'); o.push_str("province="); self.province.show(o); o.push(';'); o.push_str("duration="); self.duration.show(o); o.push(';'); o.push_str("day="); self.day.show(o); o.push(';'); o.push_str("attackers="); self.attackers.show(o); o.push(';'); o.push_str("defenders="); self.defenders.show(o); o.push(';'); o.push_str("attacker_classes="); self.attacker_classes.show(o); o.push(';'); o.push_str("defender_classes="); self.defender_classes.show(o); o.push(';'); o.push('}') } }
impl Show for LandCombatSideDetails { fn show(&self, o: &mut String) { o.push('{'); o.push_str("committed="); self.committed.show(o); o.push(';'); o.push_str("reserves="); self.reserves.show(o); o.push(';'); o.push_str("tactic_id="); self.tactic_id.show(o); o.push(';'); o.push_str("tactic_kind="); self.tactic_kind.show(o); o.push(';'); o.push_str("tactic_counter_id="); self.tactic_counter_id.show(o); o.push(';'); o.push_str("tactic_token="); self.tactic_token.show(o); o.push(';'); o.push_str("air_counts="); self.air_counts.show(o); o.push(';'); o.push_str("anti_air_attack="); self.anti_air_attack.show(o); o.push(';'); o.push_str("air_kills="); self.air_kills.show(o); o.push(';'); o.push_str("damage="); self.damage.show(o); o.push(';'); o.push_str("ground_damage="); self.ground_damage.show(o); o.push(';'); o.push_str("prevented_damage="); self.prevented_damage.show(o); o.push(';'); o.push_str("organisation_loss_sum="); self.organisation_loss_sum.show(o); o.push(';'); o.push_str("organisation_loss_count="); self.organisation_loss_count.show(o); o.push(';'); o.push_str("commander="); self.commander.show(o); o.push(';'); o.push_str("commander_skill="); self.commander_skill.show(o); o.push(';'); o.push_str("commander_category="); self.commander_category.show(o); o.push(';'); o.push_str("commander_country="); self.commander_country.show(o); o.push(';'); o.push_str("commander_experience="); self.commander_experience.show(o); o.push(';'); o.push_str("commander_name_token="); self.commander_name_token.show(o); o.push(';'); o.push_str("commander_description_token="); self.commander_description_token.show(o); o.push(';'); o.push_str("commander_formation="); self.commander_formation.show(o); o.push(';'); o.push_str("presentation="); self.presentation.show(o); o.push(';'); o.push_str("traits="); self.traits.show(o); o.push(';'); o.push_str("timed_traits="); self.timed_traits.show(o); o.push(';'); o.push_str("learning_traits="); self.learning_traits.show(o); o.push(';'); o.push('}') } }
impl Show for LandCombatSideInputs { fn show(&self, o: &mut String) { o.push('{'); o.push_str("anti_air_attack="); self.anti_air_attack.show(o); o.push(';'); o.push_str("prevented_damage="); self.prevented_damage.show(o); o.push(';'); o.push_str("skill_progress="); self.skill_progress.show(o); o.push(';'); o.push_str("skill_modifiers="); self.skill_modifiers.show(o); o.push(';'); o.push_str("description_token="); self.description_token.show(o); o.push(';'); o.push_str("timed_traits="); self.timed_traits.show(o); o.push(';'); o.push_str("learning_traits="); self.learning_traits.show(o); o.push(';'); o.push('}') } }
impl Show for LandCombatSideRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("combat="); self.combat.show(o); o.push(';'); o.push_str("indicator="); self.indicator.show(o); o.push(';'); o.push_str("flags="); self.flags.show(o); o.push(';'); o.push_str("attacker_primary="); self.attacker_primary.show(o); o.push(';'); o.push_str("attacker_secondary="); self.attacker_secondary.show(o); o.push(';'); o.push_str("defender_primary="); self.defender_primary.show(o); o.push(';'); o.push_str("defender_secondary="); self.defender_secondary.show(o); o.push(';'); o.push('}') } }
impl Show for LandCombatTacticCountryWeight { fn show(&self, o: &mut String) { o.push('{'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("tactic_id="); self.tactic_id.show(o); o.push(';'); o.push_str("modifier_key="); self.modifier_key.show(o); o.push(';'); o.push_str("metadata_flags="); self.metadata_flags.show(o); o.push(';'); o.push_str("metadata_gate="); self.metadata_gate.show(o); o.push(';'); o.push_str("country_factor_raw="); self.country_factor_raw.show(o); o.push(';'); o.push_str("accumulator_raw="); self.accumulator_raw.show(o); o.push(';'); o.push_str("accumulator_entry_present="); self.accumulator_entry_present.show(o); o.push(';'); o.push('}') } }
impl Show for LandCombatTacticInputs { fn show(&self, o: &mut String) { o.push('{'); o.push_str("preferred_tactic_ids="); self.preferred_tactic_ids.show(o); o.push(';'); o.push_str("country_weights="); self.country_weights.show(o); o.push(';'); o.push_str("country_weight_present="); self.country_weight_present.show(o); o.push(';'); o.push('}') } }
impl Show for LandDivisionContext { fn show(&self, o: &mut String) { o.push('{'); o.push_str("template="); self.template.show(o); o.push(';'); o.push_str("leader_modifier_kind="); self.leader_modifier_kind.show(o); o.push(';'); o.push_str("country_modifiers="); self.country_modifiers.show(o); o.push(';'); o.push_str("leader_modifiers="); self.leader_modifiers.show(o); o.push(';'); o.push_str("modifier_metadata="); self.modifier_metadata.show(o); o.push(';'); o.push_str("feature_flags="); self.feature_flags.show(o); o.push(';'); o.push_str("eligibility_callback="); self.eligibility_callback.show(o); o.push(';'); o.push('}') } }
impl Show for LandDivisionDamageRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("id="); self.id.show(o); o.push(';'); o.push_str("hour="); self.hour.show(o); o.push(';'); o.push_str("combat="); self.combat.show(o); o.push(';'); o.push_str("target="); self.target.show(o); o.push(';'); o.push_str("attacker="); self.attacker.show(o); o.push(';'); o.push_str("army="); self.army.show(o); o.push(';'); o.push_str("strength_raw="); self.strength_raw.show(o); o.push(';'); o.push('}') } }
impl Show for LandDivisionModifier { fn show(&self, o: &mut String) { o.push('{'); o.push_str("raw="); self.raw.show(o); o.push(';'); o.push_str("present="); self.present.show(o); o.push(';'); o.push('}') } }
impl Show for LandDivisionWidthTerm { fn show(&self, o: &mut String) { o.push('{'); o.push_str("subunit="); self.subunit.show(o); o.push(';'); o.push_str("count="); self.count.show(o); o.push(';'); o.push_str("width="); self.width.show(o); o.push(';'); o.push('}') } }
impl Show for LandEquipmentLoss { fn show(&self, o: &mut String) { o.push('{'); o.push_str("variant="); self.variant.show(o); o.push(';'); o.push_str("amount_raw="); self.amount_raw.show(o); o.push(';'); o.push('}') } }
impl Show for LandEventCoverageRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("id="); self.id.show(o); o.push(';'); o.push_str("epoch="); self.epoch.show(o); o.push(';'); o.push_str("from_hour="); self.from_hour.show(o); o.push(';'); o.push_str("to_hour="); self.to_hour.show(o); o.push(';'); o.push_str("complete="); self.complete.show(o); o.push(';'); o.push_str("lost_events="); self.lost_events.show(o); o.push(';'); o.push('}') } }
impl Show for LandResultSide { fn show(&self, o: &mut String) { o.push('{'); o.push_str("countries="); self.countries.show(o); o.push(';'); o.push_str("secondary_countries="); self.secondary_countries.show(o); o.push(';'); o.push_str("commander="); self.commander.show(o); o.push(';'); o.push_str("outcome_flags="); self.outcome_flags.show(o); o.push(';'); o.push_str("progress="); self.progress.show(o); o.push(';'); o.push('}') } }
impl Show for LandSideLosses { fn show(&self, o: &mut String) { o.push('{'); o.push_str("manpower="); self.manpower.show(o); o.push(';'); o.push_str("equipment="); self.equipment.show(o); o.push(';'); o.push('}') } }
impl Show for LandTerminalObserver { fn show(&self, o: &mut String) { o.push('{'); o.push_str("attacker="); self.attacker.show(o); o.push(';'); o.push_str("kind="); self.kind.show(o); o.push(';'); o.push_str("item="); self.item.show(o); o.push(';'); o.push_str("values="); self.values.show(o); o.push(';'); o.push('}') } }
impl Show for LandTheatreGroupRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("id="); self.id.show(o); o.push(';'); o.push_str("theatre="); self.theatre.show(o); o.push(';'); o.push_str("ordinal="); self.ordinal.show(o); o.push(';'); o.push_str("priority="); self.priority.show(o); o.push(';'); o.push_str("name="); self.name.show(o); o.push(';'); o.push('}') } }
impl Show for LandTheatreMemberRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("orders_group="); self.orders_group.show(o); o.push(';'); o.push_str("theater_group="); self.theater_group.show(o); o.push(';'); o.push_str("ordinal="); self.ordinal.show(o); o.push(';'); o.push('}') } }
impl Show for LandTheatreRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("id="); self.id.show(o); o.push(';'); o.push_str("owner="); self.owner.show(o); o.push(';'); o.push_str("ordinal="); self.ordinal.show(o); o.push(';'); o.push_str("volunteers_theatre="); self.volunteers_theatre.show(o); o.push(';'); o.push('}') } }
impl Show for LandUnitOrderRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("units="); self.units.show(o); o.push(';'); o.push('}') } }
impl Show for LaunchNavalBase { fn show(&self, o: &mut String) { o.push('{'); o.push_str("base_province="); self.base_province.show(o); o.push(';'); o.push_str("country="); self.country.show(o); o.push(';'); o.push('}') } }
impl Show for LaunchNavalBases { fn show(&self, o: &mut String) { match self { Self::Unavailable => o.push_str("Unavailable"), Self::Bases(a) => { o.push_str("Bases"); a.show(o) }, Self::NativeNull => o.push_str("NativeNull") } } }
impl Show for LeaderPortraitPathRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("leader="); self.leader.show(o); o.push(';'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("tag_reference="); self.tag_reference.show(o); o.push(';'); o.push_str("tag="); self.tag.show(o); o.push(';'); o.push('}') } }
impl Show for LeaderPortraitRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("leader="); self.leader.show(o); o.push(';'); o.push_str("character="); self.character.show(o); o.push(';'); o.push_str("portrait_c0="); self.portrait_c0.show(o); o.push(';'); o.push_str("portrait_e0="); self.portrait_e0.show(o); o.push(';'); o.push_str("portrait_100="); self.portrait_100.show(o); o.push(';'); o.push('}') } }
impl Show for LendLeaseAgreementRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("id="); self.id.show(o); o.push(';'); o.push_str("receiver="); self.receiver.show(o); o.push(';'); o.push_str("revision="); self.revision.show(o); o.push(';'); o.push_str("active_since="); self.active_since.show(o); o.push(';'); o.push_str("last_delivery="); self.last_delivery.show(o); o.push(';'); o.push_str("monthly="); self.monthly.show(o); o.push(';'); o.push_str("percentage="); self.percentage.show(o); o.push(';'); o.push_str("once="); self.once.show(o); o.push(';'); o.push_str("delivered="); self.delivered.show(o); o.push(';'); o.push_str("sunk="); self.sunk.show(o); o.push(';'); o.push_str("fuel_daily_raw="); self.fuel_daily_raw.show(o); o.push(';'); o.push_str("fuel_percentage_raw="); self.fuel_percentage_raw.show(o); o.push(';'); o.push_str("fuel_sent_raw="); self.fuel_sent_raw.show(o); o.push(';'); o.push_str("fuel_sunk_raw="); self.fuel_sunk_raw.show(o); o.push(';'); o.push_str("last_fuel_delivered_raw="); self.last_fuel_delivered_raw.show(o); o.push(';'); o.push('}') } }
impl Show for LendLeaseEquipmentRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("giver="); self.giver.show(o); o.push(';'); o.push_str("exchange="); self.exchange.show(o); o.push(';'); o.push_str("kind="); self.kind.show(o); o.push(';'); o.push_str("variant="); self.variant.show(o); o.push(';'); o.push_str("receiver="); self.receiver.show(o); o.push(';'); o.push_str("amount_raw="); self.amount_raw.show(o); o.push(';'); o.push('}') } }
impl Show for LexicalTokenRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("token="); self.token.show(o); o.push(';'); o.push_str("literal="); self.literal.show(o); o.push(';'); o.push('}') } }
impl Show for LocalPlayerRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("observer_country="); self.observer_country.show(o); o.push(';'); o.push('}') } }
impl Show for LocalSubunitRequirement { fn show(&self, o: &mut String) { o.push('{'); o.push_str("archetype_token="); self.archetype_token.show(o); o.push(';'); o.push_str("amount_raw="); self.amount_raw.show(o); o.push(';'); o.push('}') } }
impl Show for LogisticsEquipmentRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("archetype="); self.archetype.show(o); o.push(';'); o.push_str("token="); self.token.show(o); o.push(';'); o.push_str("balance_raw="); self.balance_raw.show(o); o.push(';'); o.push_str("stock_raw="); self.stock_raw.show(o); o.push(';'); o.push_str("available_raw="); self.available_raw.show(o); o.push(';'); o.push('}') } }
impl Show for MapEvent { fn show(&self, o: &mut String) { o.push('{'); o.push_str("sequence="); self.sequence.show(o); o.push(';'); o.push_str("hour="); self.hour.show(o); o.push(';'); o.push_str("payload="); self.payload.show(o); o.push(';'); o.push('}') } }
impl Show for MapEventBuildingDamage { fn show(&self, o: &mut String) { o.push('{'); o.push_str("building_type="); self.building_type.show(o); o.push(';'); o.push_str("province="); self.province.show(o); o.push(';'); o.push_str("controller="); self.controller.show(o); o.push(';'); o.push_str("reason="); self.reason.show(o); o.push(';'); o.push('}') } }
impl Show for MapEventBuildingReason { fn show(&self, o: &mut String) { match self { Self::Bombed => o.push_str("Bombed"), Self::Sabotaged => o.push_str("Sabotaged"), Self::Collateral => o.push_str("Collateral"), Self::Repaired => o.push_str("Repaired"), Self::Scorched => o.push_str("Scorched") } } }
impl Show for MapEventCriticalBombardment { fn show(&self, o: &mut String) { o.push('{'); o.push_str("province="); self.province.show(o); o.push(';'); o.push('}') } }
impl Show for MapEventFamilyHealth { fn show(&self, o: &mut String) { o.push('{'); o.push_str("installed="); self.installed.show(o); o.push(';'); o.push_str("enabled="); self.enabled.show(o); o.push(';'); o.push_str("complete="); self.complete.show(o); o.push(';'); o.push_str("faults="); self.faults.show(o); o.push(';'); o.push_str("missed="); self.missed.show(o); o.push(';'); o.push('}') } }
impl Show for MapEventGeneralCapture { fn show(&self, o: &mut String) { o.push('{'); o.push_str("owner="); self.owner.show(o); o.push(';'); o.push_str("captor="); self.captor.show(o); o.push(';'); o.push_str("province="); self.province.show(o); o.push(';'); o.push('}') } }
impl Show for MapEventIntelEntry { fn show(&self, o: &mut String) { o.push('{'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("level="); self.level.show(o); o.push(';'); o.push('}') } }
impl Show for MapEventParadrop { fn show(&self, o: &mut String) { o.push('{'); o.push_str("province="); self.province.show(o); o.push(';'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("lost="); self.lost.show(o); o.push(';'); o.push_str("fog="); self.fog.show(o); o.push(';'); o.push('}') } }
impl Show for MapEventPayload { fn show(&self, o: &mut String) { match self { Self::FakeDivisionRevealed(a) => { o.push_str("FakeDivisionRevealed"); a.show(o) }, Self::RailwayGunOverrun(a) => { o.push_str("RailwayGunOverrun"); a.show(o) }, Self::CriticalShoreBombardment(a) => { o.push_str("CriticalShoreBombardment"); a.show(o) }, Self::GeneralCaptured(a) => { o.push_str("GeneralCaptured"); a.show(o) }, Self::ParadropLanding(a) => { o.push_str("ParadropLanding"); a.show(o) }, Self::ResistanceActivity(a) => { o.push_str("ResistanceActivity"); a.show(o) }, Self::BuildingDamage(a) => { o.push_str("BuildingDamage"); a.show(o) }, Self::ScriptedMapRefresh(a) => { o.push_str("ScriptedMapRefresh"); a.show(o) } } } }
impl Show for MapEventResistance { fn show(&self, o: &mut String) { o.push('{'); o.push_str("province="); self.province.show(o); o.push(';'); o.push_str("controller="); self.controller.show(o); o.push(';'); o.push_str("overlord="); self.overlord.show(o); o.push(';'); o.push_str("key="); self.key.show(o); o.push(';'); o.push('}') } }
impl Show for MapEventUnitIntel { fn show(&self, o: &mut String) { o.push('{'); o.push_str("owner="); self.owner.show(o); o.push(';'); o.push_str("anchor_province="); self.anchor_province.show(o); o.push(';'); o.push_str("visibility_province="); self.visibility_province.show(o); o.push(';'); o.push_str("fog="); self.fog.show(o); o.push(';'); o.push_str("intel="); self.intel.show(o); o.push(';'); o.push('}') } }
impl Show for MapEventsRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("epoch="); self.epoch.show(o); o.push(';'); o.push_str("from_hour="); self.from_hour.show(o); o.push(';'); o.push_str("to_hour="); self.to_hour.show(o); o.push(';'); o.push_str("first_sequence="); self.first_sequence.show(o); o.push(';'); o.push_str("next_sequence="); self.next_sequence.show(o); o.push(';'); o.push_str("health="); self.health.show(o); o.push(';'); o.push_str("events="); self.events.show(o); o.push(';'); o.push('}') } }
impl Show for MarketContractRuntime { fn show(&self, o: &mut String) { o.push('{'); o.push_str("route_equipment="); self.route_equipment.show(o); o.push(';'); o.push_str("route_length="); self.route_length.show(o); o.push(';'); o.push_str("route_type="); self.route_type.show(o); o.push(';'); o.push_str("route_request="); self.route_request.show(o); o.push(';'); o.push_str("route_sunk_convoys_raw="); self.route_sunk_convoys_raw.show(o); o.push(';'); o.push_str("period_days="); self.period_days.show(o); o.push(';'); o.push_str("meta_cic_raw="); self.meta_cic_raw.show(o); o.push(';'); o.push_str("meta_convoys_raw="); self.meta_convoys_raw.show(o); o.push(';'); o.push_str("meta_efficiency_raw="); self.meta_efficiency_raw.show(o); o.push(';'); o.push_str("history_factory_raw="); self.history_factory_raw.show(o); o.push(';'); o.push_str("history_equipment_raw="); self.history_equipment_raw.show(o); o.push(';'); o.push_str("history_collected_raw="); self.history_collected_raw.show(o); o.push(';'); o.push('}') } }
impl Show for MarketContractTermsRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("runtime="); self.runtime.show(o); o.push(';'); o.push_str("variables="); self.variables.show(o); o.push(';'); o.push_str("variable_state="); self.variable_state.show(o); o.push(';'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("id="); self.id.show(o); o.push(';'); o.push_str("kind="); self.kind.show(o); o.push(';'); o.push_str("buyer="); self.buyer.show(o); o.push(';'); o.push_str("speed="); self.speed.show(o); o.push(';'); o.push_str("equipment="); self.equipment.show(o); o.push(';'); o.push_str("prices="); self.prices.show(o); o.push(';'); o.push_str("price_levels="); self.price_levels.show(o); o.push(';'); o.push_str("subsidies="); self.subsidies.show(o); o.push(';'); o.push('}') } }
impl Show for MarketEquipment { fn show(&self, o: &mut String) { o.push('{'); o.push_str("variant="); self.variant.show(o); o.push(';'); o.push_str("amount_raw="); self.amount_raw.show(o); o.push(';'); o.push('}') } }
impl Show for MarketEventRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("id="); self.id.show(o); o.push(';'); o.push_str("occurrence="); self.occurrence.show(o); o.push(';'); o.push_str("hour="); self.hour.show(o); o.push(';'); o.push_str("agreement="); self.agreement.show(o); o.push(';'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("receiver="); self.receiver.show(o); o.push(';'); o.push_str("kind="); self.kind.show(o); o.push(';'); o.push_str("mode="); self.mode.show(o); o.push(';'); o.push_str("ordinal="); self.ordinal.show(o); o.push(';'); o.push_str("variant="); self.variant.show(o); o.push(';'); o.push_str("amount_raw="); self.amount_raw.show(o); o.push(';'); o.push_str("auxiliary_raw="); self.auxiliary_raw.show(o); o.push(';'); o.push_str("total_raw="); self.total_raw.show(o); o.push(';'); o.push_str("lost_total_raw="); self.lost_total_raw.show(o); o.push(';'); o.push_str("date="); self.date.show(o); o.push(';'); o.push_str("flags="); self.flags.show(o); o.push(';'); o.push('}') } }
impl Show for MarketPool { fn show(&self, o: &mut String) { o.push('{'); o.push_str("allow_zero="); self.allow_zero.show(o); o.push(';'); o.push_str("items="); self.items.show(o); o.push(';'); o.push('}') } }
impl Show for MarketPriceLevel { fn show(&self, o: &mut String) { o.push('{'); o.push_str("variant="); self.variant.show(o); o.push(';'); o.push_str("level="); self.level.show(o); o.push(';'); o.push('}') } }
impl Show for MarketSubsidy { fn show(&self, o: &mut String) { o.push('{'); o.push_str("cic_raw="); self.cic_raw.show(o); o.push(';'); o.push_str("archetype="); self.archetype.show(o); o.push(';'); o.push_str("kind="); self.kind.show(o); o.push(';'); o.push_str("targets="); self.targets.show(o); o.push(';'); o.push_str("trigger="); self.trigger.show(o); o.push(';'); o.push('}') } }
impl Show for MarketVariable { fn show(&self, o: &mut String) { o.push('{'); o.push_str("name="); self.name.show(o); o.push(';'); o.push_str("amount_raw="); self.amount_raw.show(o); o.push(';'); o.push('}') } }
impl Show for game_values::modifier_breakdown::Node { fn show(&self, o: &mut String) { o.push('{'); o.push_str("children="); self.children.show(o); o.push(';'); o.push_str("value="); self.value.show(o); o.push(';'); o.push_str("name="); self.name.show(o); o.push(';'); o.push('}') } }
impl Show for ModifierDefinitionRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("index="); self.index.show(o); o.push(';'); o.push_str("token="); self.token.show(o); o.push(';'); o.push_str("name_key="); self.name_key.show(o); o.push(';'); o.push_str("postfix_key="); self.postfix_key.show(o); o.push(';'); o.push_str("argument="); self.argument.show(o); o.push(';'); o.push_str("flags="); self.flags.show(o); o.push(';'); o.push_str("category_mask="); self.category_mask.show(o); o.push(';'); o.push_str("feature_selector="); self.feature_selector.show(o); o.push(';'); o.push_str("precision="); self.precision.show(o); o.push(';'); o.push_str("eligibility="); self.eligibility.show(o); o.push(';'); o.push('}') } }
impl Show for MovementDefines { fn show(&self, o: &mut String) { o.push('{'); o.push_str("out_of_supply_speed="); self.out_of_supply_speed.show(o); o.push(';'); o.push_str("retreat_speed="); self.retreat_speed.show(o); o.push(';'); o.push_str("withdrawal_speed="); self.withdrawal_speed.show(o); o.push(';'); o.push_str("out_of_fuel_speed="); self.out_of_fuel_speed.show(o); o.push(';'); o.push_str("fuel_capacity_scale="); self.fuel_capacity_scale.show(o); o.push(';'); o.push_str("supply_days="); self.supply_days.show(o); o.push(';'); o.push_str("supply_grace="); self.supply_grace.show(o); o.push(';'); o.push_str("air_speed="); self.air_speed.show(o); o.push(';'); o.push_str("air_defense_denominator="); self.air_defense_denominator.show(o); o.push(';'); o.push_str("air_defense_reduction="); self.air_defense_reduction.show(o); o.push(';'); o.push_str("out_of_supply_attrition="); self.out_of_supply_attrition.show(o); o.push(';'); o.push('}') } }
impl Show for MovementStateTermRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("state="); self.state.show(o); o.push(';'); o.push_str("roster="); self.roster.show(o); o.push(';'); o.push_str("owner="); self.owner.show(o); o.push(';'); o.push_str("terms="); self.terms.show(o); o.push(';'); o.push('}') } }
impl Show for NameOperands { fn show(&self, o: &mut String) { o.push('{'); o.push_str("kind="); self.kind.show(o); o.push(';'); o.push_str("order="); self.order.show(o); o.push(';'); o.push_str("ordered="); self.ordered.show(o); o.push(';'); o.push_str("programmatic="); self.programmatic.show(o); o.push(';'); o.push_str("custom="); self.custom.show(o); o.push(';'); o.push_str("group="); self.group.show(o); o.push(';'); o.push('}') } }
impl Show for NavalAccidentReportRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("ordinal="); self.ordinal.show(o); o.push(';'); o.push_str("kind="); self.kind.show(o); o.push(';'); o.push_str("mine_owner="); self.mine_owner.show(o); o.push(';'); o.push_str("region="); self.region.show(o); o.push(';'); o.push_str("equipment="); self.equipment.show(o); o.push(';'); o.push_str("damage="); self.damage.show(o); o.push(';'); o.push_str("sunk="); self.sunk.show(o); o.push(';'); o.push_str("ship="); self.ship.show(o); o.push(';'); o.push_str("owner="); self.owner.show(o); o.push(';'); o.push_str("expire_hour="); self.expire_hour.show(o); o.push(';'); o.push('}') } }
impl Show for NavalBaseRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("province="); self.province.show(o); o.push(';'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("level="); self.level.show(o); o.push(';'); o.push_str("healthy_level="); self.healthy_level.show(o); o.push(';'); o.push_str("countries="); self.countries.show(o); o.push(';'); o.push_str("countries_unreadable="); self.countries_unreadable.show(o); o.push(';'); o.push_str("country_tags="); self.country_tags.show(o); o.push(';'); o.push('}') } }
impl Show for NavalCombatAirBaseWingHandlesRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("base="); self.base.show(o); o.push(';'); o.push_str("wings="); self.wings.show(o); o.push(';'); o.push('}') } }
impl Show for NavalCombatAirEfficiency { fn show(&self, o: &mut String) { o.push('{'); o.push_str("source="); self.source.show(o); o.push(';'); o.push_str("pool_type_flags="); self.pool_type_flags.show(o); o.push(';'); o.push_str("mission="); self.mission.show(o); o.push(';'); o.push_str("container_present="); self.container_present.show(o); o.push(';'); o.push_str("base_crowding="); self.base_crowding.show(o); o.push(';'); o.push_str("night="); self.night.show(o); o.push(';'); o.push_str("modifiers="); self.modifiers.show(o); o.push(';'); o.push_str("modifier_metadata="); self.modifier_metadata.show(o); o.push(';'); o.push_str("feature_flags="); self.feature_flags.show(o); o.push(';'); o.push_str("eligibility_callback="); self.eligibility_callback.show(o); o.push(';'); o.push('}') } }
impl Show for NavalCombatAirEfficiencyModifier { fn show(&self, o: &mut String) { o.push('{'); o.push_str("raw="); self.raw.show(o); o.push(';'); o.push_str("present="); self.present.show(o); o.push(';'); o.push('}') } }
impl Show for NavalCombatAirHit { fn show(&self, o: &mut String) { o.push('{'); o.push_str("variant="); self.variant.show(o); o.push(';'); o.push_str("count="); self.count.show(o); o.push(';'); o.push_str("country="); self.country.show(o); o.push(';'); o.push('}') } }
impl Show for NavalCombatAirWingKill { fn show(&self, o: &mut String) { o.push('{'); o.push_str("wing="); self.wing.show(o); o.push(';'); o.push_str("index="); self.index.show(o); o.push(';'); o.push_str("category="); self.category.show(o); o.push(';'); o.push_str("count="); self.count.show(o); o.push(';'); o.push('}') } }
impl Show for NavalCombatDamage { fn show(&self, o: &mut String) { o.push('{'); o.push_str("source="); self.source.show(o); o.push(';'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("damage="); self.damage.show(o); o.push(';'); o.push('}') } }
impl Show for NavalCombatDetailsRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("combat="); self.combat.show(o); o.push(';'); o.push_str("province="); self.province.show(o); o.push(';'); o.push_str("day="); self.day.show(o); o.push(';'); o.push_str("duration="); self.duration.show(o); o.push(';'); o.push_str("progress="); self.progress.show(o); o.push(';'); o.push_str("sides="); self.sides.show(o); o.push(';'); o.push_str("custom_sea="); self.custom_sea.show(o); o.push(';'); o.push_str("custom_sea_error="); self.custom_sea_error.show(o); o.push(';'); o.push('}') } }
impl Show for NavalCombatHit { fn show(&self, o: &mut String) { o.push('{'); o.push_str("target_slot="); self.target_slot.show(o); o.push(';'); o.push_str("target_name="); self.target_name.show(o); o.push(';'); o.push_str("convoy="); self.convoy.show(o); o.push(';'); o.push_str("damage="); self.damage.show(o); o.push(';'); o.push_str("denominator="); self.denominator.show(o); o.push(';'); o.push_str("last_hit="); self.last_hit.show(o); o.push(';'); o.push('}') } }
impl Show for NavalCombatLastTarget { fn show(&self, o: &mut String) { o.push('{'); o.push_str("present="); self.present.show(o); o.push(';'); o.push_str("is_convoy="); self.is_convoy.show(o); o.push(';'); o.push_str("target_group_member_count="); self.target_group_member_count.show(o); o.push(';'); o.push('}') } }
impl Show for NavalCombatParticipantRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("combat="); self.combat.show(o); o.push(';'); o.push_str("side="); self.side.show(o); o.push(';'); o.push_str("battle_slot="); self.battle_slot.show(o); o.push(';'); o.push_str("ship="); self.ship.show(o); o.push(';'); o.push_str("owner="); self.owner.show(o); o.push(';'); o.push_str("state="); self.state.show(o); o.push(';'); o.push('}') } }
impl Show for NavalCombatPlane { fn show(&self, o: &mut String) { o.push('{'); o.push_str("wing_types="); self.wing_types.show(o); o.push(';'); o.push_str("source="); self.source.show(o); o.push(';'); o.push_str("group_index="); self.group_index.show(o); o.push(';'); o.push_str("index="); self.index.show(o); o.push(';'); o.push_str("carrier_slot="); self.carrier_slot.show(o); o.push(';'); o.push_str("carrier_member_present="); self.carrier_member_present.show(o); o.push(';'); o.push_str("carrier_state="); self.carrier_state.show(o); o.push(';'); o.push_str("air_base="); self.air_base.show(o); o.push(';'); o.push_str("wings="); self.wings.show(o); o.push(';'); o.push_str("initial_planes="); self.initial_planes.show(o); o.push(';'); o.push_str("current_planes="); self.current_planes.show(o); o.push(';'); o.push_str("casualties="); self.casualties.show(o); o.push(';'); o.push_str("time_duration="); self.time_duration.show(o); o.push(';'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("date="); self.date.show(o); o.push(';'); o.push_str("flags="); self.flags.show(o); o.push(';'); o.push_str("variant="); self.variant.show(o); o.push(';'); o.push_str("naval_hits="); self.naval_hits.show(o); o.push(';'); o.push_str("air_hits="); self.air_hits.show(o); o.push(';'); o.push_str("kills="); self.kills.show(o); o.push(';'); o.push_str("efficiency="); self.efficiency.show(o); o.push(';'); o.push('}') } }
impl Show for NavalCombatResultDetailsRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("result="); self.result.show(o); o.push(';'); o.push_str("sides="); self.sides.show(o); o.push(';'); o.push('}') } }
impl Show for NavalCombatRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("id="); self.id.show(o); o.push(';'); o.push_str("province="); self.province.show(o); o.push(';'); o.push_str("attacker_positioning="); self.attacker_positioning.show(o); o.push(';'); o.push_str("defender_positioning="); self.defender_positioning.show(o); o.push(';'); o.push_str("attacker_anti_air="); self.attacker_anti_air.show(o); o.push(';'); o.push_str("defender_anti_air="); self.defender_anti_air.show(o); o.push(';'); o.push_str("registry_ordinal="); self.registry_ordinal.show(o); o.push(';'); o.push('}') } }
impl Show for NavalCombatShipRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("combat="); self.combat.show(o); o.push(';'); o.push_str("side="); self.side.show(o); o.push(';'); o.push_str("battle_slot="); self.battle_slot.show(o); o.push(';'); o.push_str("ship="); self.ship.show(o); o.push(';'); o.push_str("owner="); self.owner.show(o); o.push(';'); o.push_str("state="); self.state.show(o); o.push(';'); o.push_str("member_source="); self.member_source.show(o); o.push(';'); o.push_str("group_index="); self.group_index.show(o); o.push(';'); o.push_str("member_index="); self.member_index.show(o); o.push(';'); o.push_str("convoy="); self.convoy.show(o); o.push(';'); o.push_str("subunit_index="); self.subunit_index.show(o); o.push(';'); o.push_str("formation_type="); self.formation_type.show(o); o.push(';'); o.push_str("build_cost_ic="); self.build_cost_ic.show(o); o.push(';'); o.push_str("cached_strength_ratio="); self.cached_strength_ratio.show(o); o.push(';'); o.push_str("pride="); self.pride.show(o); o.push(';'); o.push_str("is_convoy="); self.is_convoy.show(o); o.push(';'); o.push_str("name="); self.name.show(o); o.push(';'); o.push_str("type_name="); self.type_name.show(o); o.push(';'); o.push_str("sprite="); self.sprite.show(o); o.push(';'); o.push_str("sunk_by="); self.sunk_by.show(o); o.push(';'); o.push_str("variant="); self.variant.show(o); o.push(';'); o.push_str("arrival_hours="); self.arrival_hours.show(o); o.push(';'); o.push_str("received_criticals="); self.received_criticals.show(o); o.push(';'); o.push_str("evacuation_state="); self.evacuation_state.show(o); o.push(';'); o.push_str("detection_state="); self.detection_state.show(o); o.push(';'); o.push_str("escape_progress="); self.escape_progress.show(o); o.push(';'); o.push_str("escape_speed_base="); self.escape_speed_base.show(o); o.push(';'); o.push_str("last_target="); self.last_target.show(o); o.push(';'); o.push_str("received_damage="); self.received_damage.show(o); o.push(';'); o.push_str("live_ship="); self.live_ship.show(o); o.push(';'); o.push_str("live_convoy="); self.live_convoy.show(o); o.push(';'); o.push_str("strength="); self.strength.show(o); o.push(';'); o.push_str("organisation="); self.organisation.show(o); o.push(';'); o.push_str("base_organisation="); self.base_organisation.show(o); o.push(';'); o.push_str("maximum_hit_points="); self.maximum_hit_points.show(o); o.push(';'); o.push_str("formation_flags="); self.formation_flags.show(o); o.push(';'); o.push_str("weapon_context="); self.weapon_context.show(o); o.push(';'); o.push_str("damage_entries="); self.damage_entries.show(o); o.push(';'); o.push_str("air_hits="); self.air_hits.show(o); o.push(';'); o.push_str("naval_hits="); self.naval_hits.show(o); o.push(';'); o.push('}') } }
impl Show for NavalCombatSideDetails { fn show(&self, o: &mut String) { o.push('{'); o.push_str("damage_history="); self.damage_history.show(o); o.push(';'); o.push_str("original_health="); self.original_health.show(o); o.push(';'); o.push_str("total_damage="); self.total_damage.show(o); o.push(';'); o.push_str("damage_by_type="); self.damage_by_type.show(o); o.push(';'); o.push_str("commander="); self.commander.show(o); o.push(';'); o.push_str("engaged="); self.engaged.show(o); o.push(';'); o.push_str("retreating="); self.retreating.show(o); o.push(';'); o.push_str("capital_screening="); self.capital_screening.show(o); o.push(';'); o.push_str("carrier_screening="); self.carrier_screening.show(o); o.push(';'); o.push_str("positioning="); self.positioning.show(o); o.push(';'); o.push_str("anti_air="); self.anti_air.show(o); o.push(';'); o.push_str("planes="); self.planes.show(o); o.push(';'); o.push_str("summary="); self.summary.show(o); o.push(';'); o.push_str("commander_inputs="); self.commander_inputs.show(o); o.push(';'); o.push_str("units="); self.units.show(o); o.push(';'); o.push('}') } }
impl Show for NavalCombatSummaryInputs { fn show(&self, o: &mut String) { o.push('{'); o.push_str("recent_join_penalty="); self.recent_join_penalty.show(o); o.push(';'); o.push_str("escort_bonus="); self.escort_bonus.show(o); o.push(';'); o.push_str("countries="); self.countries.show(o); o.push(';'); o.push_str("secondary_countries="); self.secondary_countries.show(o); o.push(';'); o.push_str("modifiers="); self.modifiers.show(o); o.push(';'); o.push_str("modifier_metadata="); self.modifier_metadata.show(o); o.push(';'); o.push_str("feature_flags="); self.feature_flags.show(o); o.push(';'); o.push_str("eligibility_callback="); self.eligibility_callback.show(o); o.push(';'); o.push('}') } }
impl Show for NavalCombatSummaryModifier { fn show(&self, o: &mut String) { o.push('{'); o.push_str("raw="); self.raw.show(o); o.push(';'); o.push_str("present="); self.present.show(o); o.push(';'); o.push('}') } }
impl Show for NavalCombatTransferRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("combat="); self.combat.show(o); o.push(';'); o.push_str("transfers="); self.transfers.show(o); o.push(';'); o.push('}') } }
impl Show for NavalCommanderInputs { fn show(&self, o: &mut String) { o.push('{'); o.push_str("commander="); self.commander.show(o); o.push(';'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("category="); self.category.show(o); o.push(';'); o.push_str("experience="); self.experience.show(o); o.push(';'); o.push_str("skills="); self.skills.show(o); o.push(';'); o.push_str("skill_definitions="); self.skill_definitions.show(o); o.push(';'); o.push_str("next_skill="); self.next_skill.show(o); o.push(';'); o.push_str("name="); self.name.show(o); o.push(';'); o.push_str("description="); self.description.show(o); o.push(';'); o.push_str("presentation="); self.presentation.show(o); o.push(';'); o.push_str("traits="); self.traits.show(o); o.push(';'); o.push_str("learning_traits="); self.learning_traits.show(o); o.push(';'); o.push_str("learning_threshold="); self.learning_threshold.show(o); o.push(';'); o.push_str("modifiers="); self.modifiers.show(o); o.push(';'); o.push_str("modifier_feature_flags="); self.modifier_feature_flags.show(o); o.push(';'); o.push_str("modifier_callback_kind="); self.modifier_callback_kind.show(o); o.push(';'); o.push_str("tooltips="); self.tooltips.show(o); o.push(';'); o.push_str("timed_traits="); self.timed_traits.show(o); o.push(';'); o.push('}') } }
impl Show for NavalDamageSource { fn show(&self, o: &mut String) { o.push('{'); o.push_str("token="); self.token.show(o); o.push(';'); o.push_str("damage="); self.damage.show(o); o.push(';'); o.push('}') } }
impl Show for NavalEngagementTarget { fn show(&self, o: &mut String) { o.push('{'); o.push_str("reference="); self.reference.show(o); o.push(';'); o.push_str("resolves="); self.resolves.show(o); o.push(';'); o.push('}') } }
impl Show for NavalMineLevelRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("region="); self.region.show(o); o.push(';'); o.push_str("raw_mines="); self.raw_mines.show(o); o.push(';'); o.push('}') } }
impl Show for NavalMissionCommanderRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("reference="); self.reference.show(o); o.push(';'); o.push_str("source="); self.source.show(o); o.push(';'); o.push_str("coordination="); self.coordination.show(o); o.push(';'); o.push_str("detection="); self.detection.show(o); o.push(';'); o.push_str("speed="); self.speed.show(o); o.push(';'); o.push_str("spotting="); self.spotting.show(o); o.push(';'); o.push_str("night_spotting="); self.night_spotting.show(o); o.push(';'); o.push_str("visibility="); self.visibility.show(o); o.push(';'); o.push_str("raiding="); self.raiding.show(o); o.push(';'); o.push_str("range="); self.range.show(o); o.push(';'); o.push_str("range_factor="); self.range_factor.show(o); o.push(';'); o.push('}') } }
impl Show for NavalMissionCountryRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("coordination="); self.coordination.show(o); o.push(';'); o.push_str("detection="); self.detection.show(o); o.push(';'); o.push_str("speed="); self.speed.show(o); o.push(';'); o.push_str("spotting="); self.spotting.show(o); o.push(';'); o.push_str("night_spotting="); self.night_spotting.show(o); o.push(';'); o.push_str("visibility="); self.visibility.show(o); o.push(';'); o.push_str("raiding="); self.raiding.show(o); o.push(';'); o.push_str("escort="); self.escort.show(o); o.push(';'); o.push_str("weather_reduction="); self.weather_reduction.show(o); o.push(';'); o.push_str("range="); self.range.show(o); o.push(';'); o.push_str("range_factor="); self.range_factor.show(o); o.push(';'); o.push_str("underway="); self.underway.show(o); o.push(';'); o.push_str("hubs="); self.hubs.show(o); o.push(';'); o.push_str("escort_tree="); self.escort_tree.show(o); o.push(';'); o.push('}') } }
impl Show for NavalMissionLedgerRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("owner="); self.owner.show(o); o.push(';'); o.push_str("region="); self.region.show(o); o.push(';'); o.push_str("task_forces="); self.task_forces.show(o); o.push(';'); o.push_str("ring="); self.ring.show(o); o.push(';'); o.push_str("positive="); self.positive.show(o); o.push(';'); o.push_str("total="); self.total.show(o); o.push(';'); o.push('}') } }
impl Show for NavalMissionTaskForceRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("task_force="); self.task_force.show(o); o.push(';'); o.push_str("mission_owner="); self.mission_owner.show(o); o.push(';'); o.push_str("raiding_factor="); self.raiding_factor.show(o); o.push(';'); o.push_str("local_coordination="); self.local_coordination.show(o); o.push(';'); o.push_str("local_raiding="); self.local_raiding.show(o); o.push(';'); o.push_str("local_detection="); self.local_detection.show(o); o.push(';'); o.push_str("local_speed="); self.local_speed.show(o); o.push(';'); o.push_str("local_spotting="); self.local_spotting.show(o); o.push(';'); o.push_str("local_night_spotting="); self.local_night_spotting.show(o); o.push(';'); o.push_str("local_visibility="); self.local_visibility.show(o); o.push(';'); o.push_str("weather_coordination="); self.weather_coordination.show(o); o.push(';'); o.push_str("weather_raiding="); self.weather_raiding.show(o); o.push(';'); o.push_str("weather_detection="); self.weather_detection.show(o); o.push(';'); o.push_str("weather_speed="); self.weather_speed.show(o); o.push(';'); o.push_str("weather_spotting="); self.weather_spotting.show(o); o.push(';'); o.push_str("weather_night_spotting="); self.weather_night_spotting.show(o); o.push(';'); o.push_str("weather_visibility="); self.weather_visibility.show(o); o.push(';'); o.push_str("leader="); self.leader.show(o); o.push(';'); o.push_str("headquarters="); self.headquarters.show(o); o.push(';'); o.push_str("range_fleet="); self.range_fleet.show(o); o.push(';'); o.push_str("range_begin="); self.range_begin.show(o); o.push(';'); o.push_str("range_end="); self.range_end.show(o); o.push(';'); o.push_str("convoys="); self.convoys.show(o); o.push(';'); o.push_str("raiding_spotting="); self.raiding_spotting.show(o); o.push(';'); o.push_str("raiding_region="); self.raiding_region.show(o); o.push(';'); o.push_str("raiding_targets="); self.raiding_targets.show(o); o.push(';'); o.push_str("raiding_target_country="); self.raiding_target_country.show(o); o.push(';'); o.push_str("raiding_target_convoys="); self.raiding_target_convoys.show(o); o.push(';'); o.push_str("raiding_transport_invasion="); self.raiding_transport_invasion.show(o); o.push(';'); o.push_str("raiding_convoy_variant="); self.raiding_convoy_variant.show(o); o.push(';'); o.push_str("raiding_convoy_surface_detection="); self.raiding_convoy_surface_detection.show(o); o.push(';'); o.push_str("raiding_convoy_sub_detection="); self.raiding_convoy_sub_detection.show(o); o.push(';'); o.push_str("raiding_convoy_visibility="); self.raiding_convoy_visibility.show(o); o.push(';'); o.push_str("raiding_convoy_maximum_speed="); self.raiding_convoy_maximum_speed.show(o); o.push(';'); o.push_str("raiding_source_speed="); self.raiding_source_speed.show(o); o.push(';'); o.push_str("raiding_source_terrain_class="); self.raiding_source_terrain_class.show(o); o.push(';'); o.push_str("range_base="); self.range_base.show(o); o.push(';'); o.push_str("fuel="); self.fuel.show(o); o.push(';'); o.push_str("fuel_requested="); self.fuel_requested.show(o); o.push(';'); o.push_str("underway="); self.underway.show(o); o.push(';'); o.push_str("replenishment="); self.replenishment.show(o); o.push(';'); o.push_str("replenishment_limit="); self.replenishment_limit.show(o); o.push(';'); o.push_str("local_range="); self.local_range.show(o); o.push(';'); o.push_str("local_range_factor="); self.local_range_factor.show(o); o.push(';'); o.push_str("weather_range="); self.weather_range.show(o); o.push(';'); o.push_str("weather_range_factor="); self.weather_range_factor.show(o); o.push(';'); o.push('}') } }
impl Show for NavalModifierBreakdownRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("accumulator="); self.accumulator.show(o); o.push(';'); o.push_str("key="); self.key.show(o); o.push(';'); o.push_str("uses="); self.uses.show(o); o.push(';'); o.push_str("nodes="); self.nodes.show(o); o.push(';'); o.push('}') } }
impl Show for NavalModifierUse { fn show(&self, o: &mut String) { o.push('{'); o.push_str("combat="); self.combat.show(o); o.push(';'); o.push_str("side="); self.side.show(o); o.push(';'); o.push_str("battle_slot="); self.battle_slot.show(o); o.push(';'); o.push_str("source_scope="); self.source_scope.show(o); o.push(';'); o.push_str("source_index="); self.source_index.show(o); o.push(';'); o.push_str("order="); self.order.show(o); o.push(';'); o.push('}') } }
impl Show for NavalPatrolMissionInputRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("task_force="); self.task_force.show(o); o.push(';'); o.push_str("target="); self.target.show(o); o.push(';'); o.push_str("target_live="); self.target_live.show(o); o.push(';'); o.push_str("progress="); self.progress.show(o); o.push(';'); o.push_str("chance="); self.chance.show(o); o.push(';'); o.push_str("surface_detection="); self.surface_detection.show(o); o.push(';'); o.push_str("carrier_detection="); self.carrier_detection.show(o); o.push(';'); o.push_str("local_detection_known="); self.local_detection_known.show(o); o.push(';'); o.push_str("local_detection="); self.local_detection.show(o); o.push(';'); o.push_str("weather_detection_known="); self.weather_detection_known.show(o); o.push(';'); o.push_str("weather_detection="); self.weather_detection.show(o); o.push(';'); o.push_str("leader="); self.leader.show(o); o.push(';'); o.push_str("headquarters_known="); self.headquarters_known.show(o); o.push(';'); o.push_str("headquarters="); self.headquarters.show(o); o.push(';'); o.push_str("surface_visibility="); self.surface_visibility.show(o); o.push(';'); o.push_str("submarine_visibility="); self.submarine_visibility.show(o); o.push(';'); o.push_str("formation_class="); self.formation_class.show(o); o.push(';'); o.push_str("radar_cache="); self.radar_cache.show(o); o.push(';'); o.push_str("air_cache="); self.air_cache.show(o); o.push(';'); o.push_str("submarine_detection="); self.submarine_detection.show(o); o.push(';'); o.push_str("carrier_submarine_detection="); self.carrier_submarine_detection.show(o); o.push(';'); o.push_str("mission_owner="); self.mission_owner.show(o); o.push(';'); o.push_str("targeted_spotting_known="); self.targeted_spotting_known.show(o); o.push(';'); o.push_str("targeted_spotting="); self.targeted_spotting.show(o); o.push(';'); o.push('}') } }
impl Show for NavalPortMissionInputs { fn show(&self, o: &mut String) { o.push('{'); o.push_str("sample_hour="); self.sample_hour.show(o); o.push(';'); o.push_str("searching="); self.searching.show(o); o.push(';'); o.push_str("engagement_target="); self.engagement_target.show(o); o.push(';'); o.push_str("avoided_ship_types="); self.avoided_ship_types.show(o); o.push(';'); o.push('}') } }
impl Show for NavalProvinceCombatRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("province="); self.province.show(o); o.push(';'); o.push_str("combats="); self.combats.show(o); o.push(';'); o.push_str("kinds="); self.kinds.show(o); o.push(';'); o.push('}') } }
impl Show for NavalRefitProgressRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("line="); self.line.show(o); o.push(';'); o.push_str("progress_raw="); self.progress_raw.show(o); o.push(';'); o.push('}') } }
impl Show for NavalRefitShipRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("ship="); self.ship.show(o); o.push(';'); o.push_str("line="); self.line.show(o); o.push(';'); o.push('}') } }
impl Show for NavalRegionAccessRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("region="); self.region.show(o); o.push(';'); o.push_str("mode="); self.mode.show(o); o.push(';'); o.push('}') } }
impl Show for NavalRegionalMineRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("kind="); self.kind.show(o); o.push(';'); o.push_str("region="); self.region.show(o); o.push(';'); o.push_str("amount="); self.amount.show(o); o.push(';'); o.push('}') } }
impl Show for NavalRepairBaseRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("province="); self.province.show(o); o.push(';'); o.push_str("priority="); self.priority.show(o); o.push(';'); o.push_str("allocated_dockyards="); self.allocated_dockyards.show(o); o.push(';'); o.push('}') } }
impl Show for NavalRepairChildRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("task_force="); self.task_force.show(o); o.push(';'); o.push_str("ordinal="); self.ordinal.show(o); o.push(';'); o.push_str("child="); self.child.show(o); o.push(';'); o.push('}') } }
impl Show for NavalRepairCountryRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("max_factories_for_repair="); self.max_factories_for_repair.show(o); o.push(';'); o.push_str("max_allowed_dockyards_to_repair="); self.max_allowed_dockyards_to_repair.show(o); o.push(';'); o.push_str("num_used_dockyards="); self.num_used_dockyards.show(o); o.push(';'); o.push('}') } }
impl Show for NavalRepairFleetRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("fleet="); self.fleet.show(o); o.push(';'); o.push_str("automated_homebase="); self.automated_homebase.show(o); o.push(';'); o.push('}') } }
impl Show for NavalRepairQueueRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("province="); self.province.show(o); o.push(';'); o.push_str("ordinal="); self.ordinal.show(o); o.push(';'); o.push_str("ship="); self.ship.show(o); o.push(';'); o.push('}') } }
impl Show for NavalRepairTaskForceRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("task_force="); self.task_force.show(o); o.push(';'); o.push_str("repair_mode="); self.repair_mode.show(o); o.push(';'); o.push_str("repair_split="); self.repair_split.show(o); o.push(';'); o.push_str("repair_target="); self.repair_target.show(o); o.push(';'); o.push_str("auto_reinforcement="); self.auto_reinforcement.show(o); o.push(';'); o.push_str("refit_variant="); self.refit_variant.show(o); o.push(';'); o.push_str("refit_after_repair="); self.refit_after_repair.show(o); o.push(';'); o.push_str("composition_token="); self.composition_token.show(o); o.push(';'); o.push_str("merge_after_repair="); self.merge_after_repair.show(o); o.push(';'); o.push('}') } }
impl Show for NavalResultCountryRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("result="); self.result.show(o); o.push(';'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("ordinal="); self.ordinal.show(o); o.push(';'); o.push_str("list="); self.list.show(o); o.push(';'); o.push('}') } }
impl Show for NavalResultMemberRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("result="); self.result.show(o); o.push(';'); o.push_str("member="); self.member.show(o); o.push(';'); o.push_str("presence_value="); self.presence_value.show(o); o.push(';'); o.push_str("ordinal="); self.ordinal.show(o); o.push(';'); o.push_str("side="); self.side.show(o); o.push(';'); o.push('}') } }
impl Show for NavalResultPlane { fn show(&self, o: &mut String) { o.push('{'); o.push_str("variant="); self.variant.show(o); o.push(';'); o.push_str("variant_summary_inputs="); self.variant_summary_inputs.show(o); o.push(';'); o.push_str("initial_planes="); self.initial_planes.show(o); o.push(';'); o.push_str("current_planes="); self.current_planes.show(o); o.push(';'); o.push_str("lost_planes="); self.lost_planes.show(o); o.push(';'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("name="); self.name.show(o); o.push(';'); o.push_str("naval_hits="); self.naval_hits.show(o); o.push(';'); o.push_str("air_hits="); self.air_hits.show(o); o.push(';'); o.push('}') } }
impl Show for NavalResultRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("id="); self.id.show(o); o.push(';'); o.push_str("province="); self.province.show(o); o.push(';'); o.push_str("result_hour="); self.result_hour.show(o); o.push(';'); o.push_str("retire_hour="); self.retire_hour.show(o); o.push(';'); o.push_str("category="); self.category.show(o); o.push(';'); o.push_str("flag_a="); self.flag_a.show(o); o.push(';'); o.push_str("flag_b="); self.flag_b.show(o); o.push(';'); o.push_str("subtype="); self.subtype.show(o); o.push(';'); o.push_str("readiness="); self.readiness.show(o); o.push(';'); o.push_str("winning_side="); self.winning_side.show(o); o.push(';'); o.push_str("losing_side="); self.losing_side.show(o); o.push(';'); o.push_str("province_ordinal="); self.province_ordinal.show(o); o.push(';'); o.push('}') } }
impl Show for NavalResultShip { fn show(&self, o: &mut String) { o.push('{'); o.push_str("member="); self.member.show(o); o.push(';'); o.push_str("owner="); self.owner.show(o); o.push(';'); o.push_str("subunit_index="); self.subunit_index.show(o); o.push(';'); o.push_str("formation_type="); self.formation_type.show(o); o.push(';'); o.push_str("build_cost_ic="); self.build_cost_ic.show(o); o.push(';'); o.push_str("strength_ratio="); self.strength_ratio.show(o); o.push(';'); o.push_str("pride="); self.pride.show(o); o.push(';'); o.push_str("is_convoy="); self.is_convoy.show(o); o.push(';'); o.push_str("name="); self.name.show(o); o.push(';'); o.push_str("type_name="); self.type_name.show(o); o.push(';'); o.push_str("sprite="); self.sprite.show(o); o.push(';'); o.push_str("sunk_by="); self.sunk_by.show(o); o.push(';'); o.push_str("variant="); self.variant.show(o); o.push(';'); o.push_str("convoy_client="); self.convoy_client.show(o); o.push(';'); o.push_str("convoy_index="); self.convoy_index.show(o); o.push(';'); o.push_str("naval_hits="); self.naval_hits.show(o); o.push(';'); o.push_str("air_hits="); self.air_hits.show(o); o.push(';'); o.push('}') } }
impl Show for NavalResultSideDetails { fn show(&self, o: &mut String) { o.push('{'); o.push_str("leader="); self.leader.show(o); o.push(';'); o.push_str("hq_leader="); self.hq_leader.show(o); o.push(';'); o.push_str("hq_influences="); self.hq_influences.show(o); o.push(';'); o.push_str("ships="); self.ships.show(o); o.push(';'); o.push_str("planes="); self.planes.show(o); o.push(';'); o.push_str("hq_modifiers="); self.hq_modifiers.show(o); o.push(';'); o.push_str("commander_context="); self.commander_context.show(o); o.push(';'); o.push_str("hq_commander_context="); self.hq_commander_context.show(o); o.push(';'); o.push('}') } }
impl Show for NavalResultSourceRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("id="); self.id.show(o); o.push(';'); o.push_str("game_hour="); self.game_hour.show(o); o.push(';'); o.push_str("result="); self.result.show(o); o.push(';'); o.push_str("combat="); self.combat.show(o); o.push(';'); o.push_str("merged="); self.merged.show(o); o.push(';'); o.push_str("transient="); self.transient.show(o); o.push(';'); o.push_str("combat_created_hour="); self.combat_created_hour.show(o); o.push(';'); o.push('}') } }
impl Show for NavalSearcher { fn show(&self, o: &mut String) { o.push('{'); o.push_str("reference="); self.reference.show(o); o.push(';'); o.push_str("resolves="); self.resolves.show(o); o.push(';'); o.push_str("roster_owner="); self.roster_owner.show(o); o.push(';'); o.push('}') } }
impl Show for NavalShipModifierSource { fn show(&self, o: &mut String) { o.push('{'); o.push_str("scope="); self.scope.show(o); o.push(';'); o.push_str("index="); self.index.show(o); o.push(';'); o.push_str("selector="); self.selector.show(o); o.push(';'); o.push_str("reference="); self.reference.show(o); o.push(';'); o.push_str("weights="); self.weights.show(o); o.push(';'); o.push_str("movement="); self.movement.show(o); o.push(';'); o.push_str("dynamic_keys="); self.dynamic_keys.show(o); o.push(';'); o.push_str("terms="); self.terms.show(o); o.push(';'); o.push('}') } }
impl Show for NavalShipModifierTerm { fn show(&self, o: &mut String) { o.push('{'); o.push_str("key="); self.key.show(o); o.push(';'); o.push_str("raw="); self.raw.show(o); o.push(';'); o.push_str("metadata_flags="); self.metadata_flags.show(o); o.push(';'); o.push_str("feature_selector="); self.feature_selector.show(o); o.push(';'); o.push('}') } }
impl Show for NavalShipWeaponContext { fn show(&self, o: &mut String) { o.push('{'); o.push_str("task_force="); self.task_force.show(o); o.push(';'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("commander="); self.commander.show(o); o.push(';'); o.push_str("ship_class="); self.ship_class.show(o); o.push(';'); o.push_str("subunit="); self.subunit.show(o); o.push(';'); o.push_str("weapon_bases="); self.weapon_bases.show(o); o.push(';'); o.push_str("weather_factor="); self.weather_factor.show(o); o.push(';'); o.push_str("fuel="); self.fuel.show(o); o.push(';'); o.push_str("night="); self.night.show(o); o.push(';'); o.push_str("formation_flags="); self.formation_flags.show(o); o.push(';'); o.push_str("detection_base="); self.detection_base.show(o); o.push(';'); o.push_str("air_base="); self.air_base.show(o); o.push(';'); o.push_str("air_base_maximum="); self.air_base_maximum.show(o); o.push(';'); o.push_str("air_detection_base="); self.air_detection_base.show(o); o.push(';'); o.push_str("terrain_name="); self.terrain_name.show(o); o.push(';'); o.push_str("sources="); self.sources.show(o); o.push(';'); o.push('}') } }
impl Show for NavalSupremacyRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("region="); self.region.show(o); o.push(';'); o.push_str("region_slot="); self.region_slot.show(o); o.push(';'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("current="); self.current.show(o); o.push(';'); o.push_str("base_target="); self.base_target.show(o); o.push(';'); o.push_str("target="); self.target.show(o); o.push(';'); o.push_str("individual_ratio="); self.individual_ratio.show(o); o.push(';'); o.push_str("previous="); self.previous.show(o); o.push(';'); o.push_str("decline_from="); self.decline_from.show(o); o.push(';'); o.push('}') } }
impl Show for NavalTaskForceCompositionRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("task_force="); self.task_force.show(o); o.push(';'); o.push_str("kind="); self.kind.show(o); o.push(';'); o.push_str("ordinal="); self.ordinal.show(o); o.push(';'); o.push_str("sub_unit="); self.sub_unit.show(o); o.push(';'); o.push_str("role="); self.role.show(o); o.push(';'); o.push_str("definition="); self.definition.show(o); o.push(';'); o.push_str("amount="); self.amount.show(o); o.push(';'); o.push('}') } }
impl Show for NavalTransferUnitRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("transfer="); self.transfer.show(o); o.push(';'); o.push_str("units="); self.units.show(o); o.push(';'); o.push('}') } }
impl Show for NuclearBuildingDamage { fn show(&self, o: &mut String) { o.push('{'); o.push_str("state="); self.state.show(o); o.push(';'); o.push_str("province="); self.province.show(o); o.push(';'); o.push_str("controller="); self.controller.show(o); o.push(';'); o.push_str("building_type="); self.building_type.show(o); o.push(';'); o.push_str("amount_raw="); self.amount_raw.show(o); o.push(';'); o.push('}') } }
impl Show for NuclearEquipmentLoss { fn show(&self, o: &mut String) { o.push('{'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("wing="); self.wing.show(o); o.push(';'); o.push_str("variant="); self.variant.show(o); o.push(';'); o.push_str("amount_raw="); self.amount_raw.show(o); o.push(';'); o.push('}') } }
impl Show for NuclearStrikePart { fn show(&self, o: &mut String) { match self { Self::WarSupport => o.push_str("WarSupport"), Self::Buildings => o.push_str("Buildings"), Self::Units => o.push_str("Units"), Self::Equipment => o.push_str("Equipment") } } }
impl Show for NuclearStrikeRefusal { fn show(&self, o: &mut String) { o.push('{'); o.push_str("part="); self.part.show(o); o.push(';'); o.push_str("reason="); self.reason.show(o); o.push(';'); o.push_str("count="); self.count.show(o); o.push(';'); o.push('}') } }
impl Show for NuclearStrikeRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("id="); self.id.show(o); o.push(';'); o.push_str("hour="); self.hour.show(o); o.push(';'); o.push_str("launcher="); self.launcher.show(o); o.push(';'); o.push_str("nuke_type="); self.nuke_type.show(o); o.push(';'); o.push_str("province="); self.province.show(o); o.push(';'); o.push_str("state="); self.state.show(o); o.push(';'); o.push_str("owner="); self.owner.show(o); o.push(';'); o.push_str("controller="); self.controller.show(o); o.push(';'); o.push_str("war_support="); self.war_support.show(o); o.push(';'); o.push_str("buildings="); self.buildings.show(o); o.push(';'); o.push_str("units="); self.units.show(o); o.push(';'); o.push_str("equipment="); self.equipment.show(o); o.push(';'); o.push_str("refusals="); self.refusals.show(o); o.push(';'); o.push_str("wings="); self.wings.show(o); o.push(';'); o.push('}') } }
impl Show for NuclearUnitDamage { fn show(&self, o: &mut String) { o.push('{'); o.push_str("handle="); self.handle.show(o); o.push(';'); o.push_str("class="); self.class.show(o); o.push(';'); o.push_str("owner="); self.owner.show(o); o.push(';'); o.push_str("strength_before="); self.strength_before.show(o); o.push(';'); o.push_str("strength_after="); self.strength_after.show(o); o.push(';'); o.push_str("organisation_before="); self.organisation_before.show(o); o.push(';'); o.push_str("organisation_after="); self.organisation_after.show(o); o.push(';'); o.push_str("manpower_before="); self.manpower_before.show(o); o.push(';'); o.push_str("manpower_after="); self.manpower_after.show(o); o.push(';'); o.push('}') } }
impl Show for NuclearWarSupport { fn show(&self, o: &mut String) { o.push('{'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("before_raw="); self.before_raw.show(o); o.push(';'); o.push_str("after_raw="); self.after_raw.show(o); o.push(';'); o.push('}') } }
impl Show for NuclearWingLoss { fn show(&self, o: &mut String) { o.push('{'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("manpower_before="); self.manpower_before.show(o); o.push(';'); o.push_str("manpower_after="); self.manpower_after.show(o); o.push(';'); o.push('}') } }
impl Show for NukeRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("nuke_type="); self.nuke_type.show(o); o.push(';'); o.push_str("amount_raw="); self.amount_raw.show(o); o.push(';'); o.push_str("ready="); self.ready.show(o); o.push(';'); o.push('}') } }
impl Show for OccupationAddedTarget { fn show(&self, o: &mut String) { o.push('{'); o.push_str("value="); self.value.show(o); o.push(';'); o.push_str("controller="); self.controller.show(o); o.push(';'); o.push_str("occupied="); self.occupied.show(o); o.push(';'); o.push_str("localisation="); self.localisation.show(o); o.push(';'); o.push('}') } }
impl Show for OccupationEffect { fn show(&self, o: &mut String) { o.push('{'); o.push_str("key="); self.key.show(o); o.push(';'); o.push_str("value="); self.value.show(o); o.push(';'); o.push('}') } }
impl Show for game_values::occupation_effect::EffectExtra { fn show(&self, o: &mut String) { o.push('{'); o.push_str("child_sources="); self.child_sources.show(o); o.push(';'); o.push_str("custom_tooltips="); self.custom_tooltips.show(o); o.push(';'); o.push('}') } }
impl Show for OccupationGroupLaw { fn show(&self, o: &mut String) { o.push('{'); o.push_str("occupied="); self.occupied.show(o); o.push(';'); o.push_str("scope_country="); self.scope_country.show(o); o.push(';'); o.push_str("law="); self.law.show(o); o.push(';'); o.push('}') } }
impl Show for OccupationHover { fn show(&self, o: &mut String) { o.push('{'); o.push_str("exile_host="); self.exile_host.show(o); o.push(';'); o.push_str("legitimacy="); self.legitimacy.show(o); o.push(';'); o.push_str("flow_from="); self.flow_from.show(o); o.push(';'); o.push_str("flow="); self.flow.show(o); o.push(';'); o.push_str("gain_ratio="); self.gain_ratio.show(o); o.push(';'); o.push_str("added="); self.added.show(o); o.push(';'); o.push_str("resistance_effects="); self.resistance_effects.show(o); o.push(';'); o.push_str("compliance_effects="); self.compliance_effects.show(o); o.push(';'); o.push_str("resistance_extra="); self.resistance_extra.show(o); o.push(';'); o.push_str("compliance_extra="); self.compliance_extra.show(o); o.push(';'); o.push('}') } }
impl Show for game_values::occupation_map::Markers { fn show(&self, o: &mut String) { o.push('{'); o.push_str("stored_target="); self.stored_target.show(o); o.push(';'); o.push_str("core_country="); self.core_country.show(o); o.push(';'); o.push_str("resistance="); self.resistance.show(o); o.push(';'); o.push_str("compliance="); self.compliance.show(o); o.push(';'); o.push('}') } }
impl Show for OccupationModifierSource { fn show(&self, o: &mut String) { o.push('{'); o.push_str("section="); self.section.show(o); o.push(';'); o.push_str("source="); self.source.show(o); o.push(';'); o.push_str("key="); self.key.show(o); o.push(';'); o.push_str("total="); self.total.show(o); o.push(';'); o.push_str("nodes="); self.nodes.show(o); o.push(';'); o.push_str("failure="); self.failure.show(o); o.push(';'); o.push('}') } }
impl Show for OccupationSettingsRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("garrison_template="); self.garrison_template.show(o); o.push(';'); o.push_str("default_law_present="); self.default_law_present.show(o); o.push(';'); o.push_str("law="); self.law.show(o); o.push(';'); o.push_str("occupied="); self.occupied.show(o); o.push(';'); o.push_str("group_laws="); self.group_laws.show(o); o.push(';'); o.push_str("fallback_law="); self.fallback_law.show(o); o.push(';'); o.push('}') } }
impl Show for OfferedOption { fn show(&self, o: &mut String) { o.push('{'); o.push_str("ordinal="); self.ordinal.show(o); o.push(';'); o.push_str("label="); self.label.show(o); o.push(';'); o.push('}') } }
impl Show for OperationAssignmentRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("operation="); self.operation.show(o); o.push(';'); o.push_str("ordinal="); self.ordinal.show(o); o.push(';'); o.push_str("operative="); self.operative.show(o); o.push(';'); o.push_str("selection="); self.selection.show(o); o.push(';'); o.push('}') } }
impl Show for OperationCompletionRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("owner="); self.owner.show(o); o.push(';'); o.push_str("sequence="); self.sequence.show(o); o.push(';'); o.push_str("id="); self.id.show(o); o.push(';'); o.push_str("target="); self.target.show(o); o.push(';'); o.push_str("definition_token="); self.definition_token.show(o); o.push(';'); o.push_str("completion_hour="); self.completion_hour.show(o); o.push(';'); o.push_str("terminal="); self.terminal.show(o); o.push(';'); o.push_str("bonus="); self.bonus.show(o); o.push(';'); o.push_str("detected="); self.detected.show(o); o.push(';'); o.push_str("effect_description="); self.effect_description.show(o); o.push(';'); o.push_str("description_error="); self.description_error.show(o); o.push(';'); o.push_str("description_required="); self.description_required.show(o); o.push(';'); o.push('}') } }
impl Show for OperationEquipment { fn show(&self, o: &mut String) { o.push('{'); o.push_str("variant="); self.variant.show(o); o.push(';'); o.push_str("archetype="); self.archetype.show(o); o.push(';'); o.push_str("amount="); self.amount.show(o); o.push(';'); o.push('}') } }
impl Show for OperationEquipmentTotal { fn show(&self, o: &mut String) { o.push('{'); o.push_str("archetype="); self.archetype.show(o); o.push(';'); o.push_str("amount="); self.amount.show(o); o.push(';'); o.push('}') } }
impl Show for OperationRequirement { fn show(&self, o: &mut String) { o.push('{'); o.push_str("amount="); self.amount.show(o); o.push(';'); o.push_str("days="); self.days.show(o); o.push(';'); o.push_str("archetype="); self.archetype.show(o); o.push(';'); o.push_str("equipment="); self.equipment.show(o); o.push(';'); o.push_str("uses_time="); self.uses_time.show(o); o.push(';'); o.push('}') } }
impl Show for OperationRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("id="); self.id.show(o); o.push(';'); o.push_str("owner="); self.owner.show(o); o.push(';'); o.push_str("target="); self.target.show(o); o.push(';'); o.push_str("target_province="); self.target_province.show(o); o.push(';'); o.push_str("definition_token="); self.definition_token.show(o); o.push(';'); o.push_str("preparation_current="); self.preparation_current.show(o); o.push(';'); o.push_str("preparation_required="); self.preparation_required.show(o); o.push(';'); o.push_str("flag_40="); self.flag_40.show(o); o.push(';'); o.push_str("auto_repeat="); self.auto_repeat.show(o); o.push(';'); o.push_str("terminal="); self.terminal.show(o); o.push(';'); o.push_str("start_hour="); self.start_hour.show(o); o.push(';'); o.push_str("duration_days="); self.duration_days.show(o); o.push(';'); o.push_str("phase_count="); self.phase_count.show(o); o.push(';'); o.push_str("assigned_slots="); self.assigned_slots.show(o); o.push(';'); o.push_str("bonus="); self.bonus.show(o); o.push(';'); o.push_str("detected="); self.detected.show(o); o.push(';'); o.push_str("effect_description="); self.effect_description.show(o); o.push(';'); o.push_str("phases="); self.phases.show(o); o.push(';'); o.push_str("requirements="); self.requirements.show(o); o.push(';'); o.push_str("equipment="); self.equipment.show(o); o.push(';'); o.push_str("equipment_totals="); self.equipment_totals.show(o); o.push(';'); o.push_str("equipment_allow_zero="); self.equipment_allow_zero.show(o); o.push(';'); o.push('}') } }
impl Show for OperationTokensRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("owner="); self.owner.show(o); o.push(';'); o.push_str("target="); self.target.show(o); o.push(';'); o.push_str("tokens="); self.tokens.show(o); o.push(';'); o.push('}') } }
impl Show for OperativeEffect { fn show(&self, o: &mut String) { o.push('{'); o.push_str("owned_states="); self.owned_states.show(o); o.push(';'); o.push_str("network_gain_scale="); self.network_gain_scale.show(o); o.push(';'); o.push_str("trade_opinion="); self.trade_opinion.show(o); o.push(';'); o.push_str("modifiers="); self.modifiers.show(o); o.push(';'); o.push('}') } }
impl Show for OperativeEffectModifier { fn show(&self, o: &mut String) { o.push('{'); o.push_str("key="); self.key.show(o); o.push(';'); o.push_str("value="); self.value.show(o); o.push(';'); o.push_str("sources="); self.sources.show(o); o.push(';'); o.push('}') } }
impl Show for OperativeMembershipRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("id="); self.id.show(o); o.push(';'); o.push_str("owner_country="); self.owner_country.show(o); o.push(';'); o.push_str("roster_country="); self.roster_country.show(o); o.push(';'); o.push_str("roster_kind="); self.roster_kind.show(o); o.push(';'); o.push_str("legacy_description_length="); self.legacy_description_length.show(o); o.push(';'); o.push_str("assignment="); self.assignment.show(o); o.push(';'); o.push_str("experience_raw="); self.experience_raw.show(o); o.push(';'); o.push_str("skill="); self.skill.show(o); o.push(';'); o.push_str("capturer_country="); self.capturer_country.show(o); o.push(';'); o.push_str("captured_hour="); self.captured_hour.show(o); o.push(';'); o.push_str("action_variant="); self.action_variant.show(o); o.push(';'); o.push_str("ordinal="); self.ordinal.show(o); o.push(';'); o.push_str("target_country="); self.target_country.show(o); o.push(';'); o.push_str("operation="); self.operation.show(o); o.push(';'); o.push_str("name="); self.name.show(o); o.push(';'); o.push_str("cooldown_kind="); self.cooldown_kind.show(o); o.push(';'); o.push_str("cooldown_start_hour="); self.cooldown_start_hour.show(o); o.push(';'); o.push_str("cooldown_end_hour="); self.cooldown_end_hour.show(o); o.push(';'); o.push('}') } }
impl Show for OperativeMissionRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("active_effect="); self.active_effect.show(o); o.push(';'); o.push_str("pending_effect="); self.pending_effect.show(o); o.push(';'); o.push_str("map_selected="); self.map_selected.show(o); o.push(';'); o.push_str("map_warning="); self.map_warning.show(o); o.push(';'); o.push_str("roster_country="); self.roster_country.show(o); o.push(';'); o.push_str("id="); self.id.show(o); o.push(';'); o.push_str("ordinal="); self.ordinal.show(o); o.push(';'); o.push_str("owner_country="); self.owner_country.show(o); o.push(';'); o.push_str("assignment="); self.assignment.show(o); o.push(';'); o.push_str("cooldown_kind="); self.cooldown_kind.show(o); o.push(';'); o.push_str("cooldown_start_hour="); self.cooldown_start_hour.show(o); o.push(';'); o.push_str("cooldown_end_hour="); self.cooldown_end_hour.show(o); o.push(';'); o.push_str("variant="); self.variant.show(o); o.push(';'); o.push_str("target_country="); self.target_country.show(o); o.push(';'); o.push_str("target_state="); self.target_state.show(o); o.push(';'); o.push_str("ideology="); self.ideology.show(o); o.push(';'); o.push_str("pending_variant="); self.pending_variant.show(o); o.push(';'); o.push_str("pending_country="); self.pending_country.show(o); o.push(';'); o.push_str("pending_state="); self.pending_state.show(o); o.push(';'); o.push_str("pending_ideology="); self.pending_ideology.show(o); o.push(';'); o.push_str("portrait="); self.portrait.show(o); o.push(';'); o.push_str("root_out_country_factor="); self.root_out_country_factor.show(o); o.push(';'); o.push_str("root_out_operative_factor="); self.root_out_operative_factor.show(o); o.push(';'); o.push_str("root_out_nationality="); self.root_out_nationality.show(o); o.push(';'); o.push('}') } }
impl Show for OrderChildFront { fn show(&self, o: &mut String) { o.push('{'); o.push_str("group="); self.group.show(o); o.push(';'); o.push_str("segment_start="); self.segment_start.show(o); o.push(';'); o.push_str("segment_end="); self.segment_end.show(o); o.push(';'); o.push('}') } }
impl Show for OrderChildFrontInputs { fn show(&self, o: &mut String) { o.push('{'); o.push_str("area_province_count="); self.area_province_count.show(o); o.push(';'); o.push_str("count="); self.count.show(o); o.push(';'); o.push_str("group_child_count="); self.group_child_count.show(o); o.push(';'); o.push_str("sections="); self.sections.show(o); o.push(';'); o.push('}') } }
impl Show for OrderExecutionInputs { fn show(&self, o: &mut String) { o.push('{'); o.push_str("route_is_ok="); self.route_is_ok.show(o); o.push(';'); o.push_str("paradrop="); self.paradrop.show(o); o.push(';'); o.push('}') } }
impl Show for OrderedEnemyInputs { fn show(&self, o: &mut String) { o.push('{'); o.push_str("sample_hour="); self.sample_hour.show(o); o.push(';'); o.push_str("entries="); self.entries.show(o); o.push(';'); o.push('}') } }
impl Show for OrdersGroupAttackInputs { fn show(&self, o: &mut String) { o.push('{'); o.push_str("sample_hour="); self.sample_hour.show(o); o.push(';'); o.push_str("commander="); self.commander.show(o); o.push(';'); o.push('}') } }
impl Show for OrdersGroupCounterInputRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("group="); self.group.show(o); o.push(';'); o.push_str("withdrawing="); self.withdrawing.show(o); o.push(';'); o.push_str("hq_distance="); self.hq_distance.show(o); o.push(';'); o.push_str("leader_enroute_days="); self.leader_enroute_days.show(o); o.push(';'); o.push_str("border_war_presence="); self.border_war_presence.show(o); o.push(';'); o.push_str("invasion_source_distance="); self.invasion_source_distance.show(o); o.push(';'); o.push_str("hq_nearest_front="); self.hq_nearest_front.show(o); o.push(';'); o.push_str("template_context="); self.template_context.show(o); o.push(';'); o.push_str("attack="); self.attack.show(o); o.push(';'); o.push_str("commander_attack="); self.commander_attack.show(o); o.push(';'); o.push_str("commander_movement="); self.commander_movement.show(o); o.push(';'); o.push('}') } }
impl Show for OrdersGroupMemberRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("group="); self.group.show(o); o.push(';'); o.push_str("ordinal="); self.ordinal.show(o); o.push(';'); o.push_str("unit="); self.unit.show(o); o.push(';'); o.push('}') } }
impl Show for OrdersGroupPlanRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("group="); self.group.show(o); o.push(';'); o.push_str("red="); self.red.show(o); o.push(';'); o.push_str("green="); self.green.show(o); o.push(';'); o.push_str("blue="); self.blue.show(o); o.push(';'); o.push_str("alpha="); self.alpha.show(o); o.push(';'); o.push_str("primary_orders="); self.primary_orders.show(o); o.push(';'); o.push_str("fallback_orders="); self.fallback_orders.show(o); o.push(';'); o.push_str("name="); self.name.show(o); o.push(';'); o.push('}') } }
impl Show for OrdersGroupRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("handle="); self.handle.show(o); o.push(';'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("is_army_group="); self.is_army_group.show(o); o.push(';'); o.push_str("motorization_level="); self.motorization_level.show(o); o.push(';'); o.push_str("theatre="); self.theatre.show(o); o.push(';'); o.push_str("theatre_ordinal="); self.theatre_ordinal.show(o); o.push(';'); o.push_str("theater_group="); self.theater_group.show(o); o.push(';'); o.push_str("parent="); self.parent.show(o); o.push(';'); o.push_str("leader="); self.leader.show(o); o.push(';'); o.push_str("hq_provider="); self.hq_provider.show(o); o.push(';'); o.push_str("name="); self.name.show(o); o.push(';'); o.push('}') } }
impl Show for OwnedWargoalRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("ordinal="); self.ordinal.show(o); o.push(';'); o.push_str("recipient="); self.recipient.show(o); o.push(';'); o.push_str("goal_type="); self.goal_type.show(o); o.push(';'); o.push_str("states="); self.states.show(o); o.push(';'); o.push('}') } }
impl Show for OwnerTransportSpeedRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("owner="); self.owner.show(o); o.push(';'); o.push_str("region="); self.region.show(o); o.push(';'); o.push_str("speed="); self.speed.show(o); o.push(';'); o.push('}') } }
impl Show for ParadropPreparationInputs { fn show(&self, o: &mut String) { o.push('{'); o.push_str("progress="); self.progress.show(o); o.push(';'); o.push_str("terms="); self.terms.show(o); o.push(';'); o.push('}') } }
impl Show for ParadropPreparationTerms { fn show(&self, o: &mut String) { o.push('{'); o.push_str("target="); self.target.show(o); o.push(';'); o.push_str("country_term="); self.country_term.show(o); o.push(';'); o.push_str("relation_term="); self.relation_term.show(o); o.push(';'); o.push_str("leader_term="); self.leader_term.show(o); o.push(';'); o.push_str("days_term="); self.days_term.show(o); o.push(';'); o.push('}') } }
impl Show for ParadropTransportModifiers { fn show(&self, o: &mut String) { o.push('{'); o.push_str("country_term="); self.country_term.show(o); o.push(';'); o.push_str("commander_term="); self.commander_term.show(o); o.push(';'); o.push('}') } }
impl Show for PartyLeaderRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("party="); self.party.show(o); o.push(';'); o.push_str("ordinal="); self.ordinal.show(o); o.push(';'); o.push_str("character="); self.character.show(o); o.push(';'); o.push_str("role="); self.role.show(o); o.push(';'); o.push_str("leader_id="); self.leader_id.show(o); o.push(';'); o.push('}') } }
impl Show for PeaceConferenceRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("id="); self.id.show(o); o.push(';'); o.push_str("ordinal="); self.ordinal.show(o); o.push(';'); o.push_str("current_turn="); self.current_turn.show(o); o.push(';'); o.push_str("finalized="); self.finalized.show(o); o.push(';'); o.push('}') } }
impl Show for PeaceSettlementRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("sequence="); self.sequence.show(o); o.push(';'); o.push_str("conference="); self.conference.show(o); o.push(';'); o.push_str("hour="); self.hour.show(o); o.push(';'); o.push_str("winners="); self.winners.show(o); o.push(';'); o.push_str("losers="); self.losers.show(o); o.push(';'); o.push_str("actions="); self.actions.show(o); o.push(';'); o.push_str("transfers="); self.transfers.show(o); o.push(';'); o.push_str("subjects="); self.subjects.show(o); o.push(';'); o.push_str("failure="); self.failure.show(o); o.push(';'); o.push_str("omitted="); self.omitted.show(o); o.push(';'); o.push('}') } }
impl Show for PlayerRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("ordinal="); self.ordinal.show(o); o.push(';'); o.push_str("id="); self.id.show(o); o.push(';'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("flags="); self.flags.show(o); o.push(';'); o.push_str("user="); self.user.show(o); o.push(';'); o.push_str("name="); self.name.show(o); o.push(';'); o.push('}') } }
impl Show for PoliticalPartyRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("id="); self.id.show(o); o.push(';'); o.push_str("popularity="); self.popularity.show(o); o.push(';'); o.push_str("is_ruling="); self.is_ruling.show(o); o.push(';'); o.push_str("token="); self.token.show(o); o.push(';'); o.push_str("tag="); self.tag.show(o); o.push(';'); o.push_str("name_default="); self.name_default.show(o); o.push(';'); o.push_str("name="); self.name.show(o); o.push(';'); o.push_str("long_name="); self.long_name.show(o); o.push(';'); o.push('}') } }
impl Show for PoliticalRuntimeScalars { fn show(&self, o: &mut String) { o.push('{'); o.push_str("sample_hour="); self.sample_hour.show(o); o.push(';'); o.push_str("river_small="); self.river_small.show(o); o.push(';'); o.push_str("river_large="); self.river_large.show(o); o.push(';'); o.push_str("night="); self.night.show(o); o.push(';'); o.push_str("fort="); self.fort.show(o); o.push(';'); o.push_str("move_strength_threshold="); self.move_strength_threshold.show(o); o.push(';'); o.push_str("move_organisation_threshold="); self.move_organisation_threshold.show(o); o.push(';'); o.push('}') } }
impl Show for PoliticsCaptureCoverageRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("instance="); self.instance.show(o); o.push(';'); o.push_str("epoch="); self.epoch.show(o); o.push(';'); o.push_str("since_hour="); self.since_hour.show(o); o.push(';'); o.push_str("through_hour="); self.through_hour.show(o); o.push(';'); o.push_str("streams="); self.streams.show(o); o.push(';'); o.push('}') } }
impl Show for PoliticsRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("last_election="); self.last_election.show(o); o.push(';'); o.push_str("election_frequency="); self.election_frequency.show(o); o.push(';'); o.push_str("elections_allowed="); self.elections_allowed.show(o); o.push(';'); o.push_str("capital="); self.capital.show(o); o.push(';'); o.push_str("ruling_party="); self.ruling_party.show(o); o.push(';'); o.push_str("original_capital="); self.original_capital.show(o); o.push(';'); o.push_str("has_elections="); self.has_elections.show(o); o.push(';'); o.push_str("election_interval="); self.election_interval.show(o); o.push(';'); o.push_str("next_election_cache="); self.next_election_cache.show(o); o.push(';'); o.push('}') } }
impl Show for PowerBalanceMemberRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("record="); self.record.show(o); o.push(';'); o.push_str("ordinal="); self.ordinal.show(o); o.push(';'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("daily_raw="); self.daily_raw.show(o); o.push(';'); o.push_str("weekly_raw="); self.weekly_raw.show(o); o.push(';'); o.push_str("daily_present="); self.daily_present.show(o); o.push(';'); o.push_str("weekly_present="); self.weekly_present.show(o); o.push(';'); o.push_str("daily_flags="); self.daily_flags.show(o); o.push(';'); o.push_str("weekly_flags="); self.weekly_flags.show(o); o.push(';'); o.push('}') } }
impl Show for PowerBalanceModifierBreakdownRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("record="); self.record.show(o); o.push(';'); o.push_str("sources="); self.sources.show(o); o.push(';'); o.push_str("daily="); self.daily.show(o); o.push(';'); o.push_str("weekly="); self.weekly.show(o); o.push(';'); o.push('}') } }
impl Show for PowerBalanceOverrideRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("record="); self.record.show(o); o.push(';'); o.push_str("ordinal="); self.ordinal.show(o); o.push(';'); o.push_str("side="); self.side.show(o); o.push(';'); o.push_str("gfx="); self.gfx.show(o); o.push(';'); o.push('}') } }
impl Show for PowerBalanceRangeRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("record="); self.record.show(o); o.push(';'); o.push_str("ordinal="); self.ordinal.show(o); o.push(';'); o.push_str("identity="); self.identity.show(o); o.push(';'); o.push('}') } }
impl Show for PowerBalanceRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("ordinal="); self.ordinal.show(o); o.push(';'); o.push_str("value_raw="); self.value_raw.show(o); o.push(';'); o.push_str("balance="); self.balance.show(o); o.push(';'); o.push_str("left="); self.left.show(o); o.push(';'); o.push_str("right="); self.right.show(o); o.push(';'); o.push_str("trending="); self.trending.show(o); o.push(';'); o.push_str("active_range="); self.active_range.show(o); o.push(';'); o.push('}') } }
impl Show for PowerIdentity { fn show(&self, o: &mut String) { o.push('{'); o.push_str("action="); self.action.show(o); o.push(';'); o.push_str("item_token="); self.item_token.show(o); o.push(';'); o.push_str("item_key="); self.item_key.show(o); o.push(';'); o.push_str("slot_key="); self.slot_key.show(o); o.push(';'); o.push_str("character="); self.character.show(o); o.push(';'); o.push_str("object_kind="); self.object_kind.show(o); o.push(';'); o.push_str("object_reference="); self.object_reference.show(o); o.push(';'); o.push_str("target_country="); self.target_country.show(o); o.push(';'); o.push_str("target_state="); self.target_state.show(o); o.push(';'); o.push_str("target_region="); self.target_region.show(o); o.push(';'); o.push_str("origin_kind="); self.origin_kind.show(o); o.push(';'); o.push_str("origin_token="); self.origin_token.show(o); o.push(';'); o.push_str("origin_key="); self.origin_key.show(o); o.push(';'); o.push('}') } }
impl Show for PreferredTacticRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("tactic_id="); self.tactic_id.show(o); o.push(';'); o.push_str("token="); self.token.show(o); o.push(';'); o.push('}') } }
impl Show for ProductionLicenseRecordRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("owner="); self.owner.show(o); o.push(';'); o.push_str("ordinal="); self.ordinal.show(o); o.push(';'); o.push_str("giver="); self.giver.show(o); o.push(';'); o.push_str("lended_cic="); self.lended_cic.show(o); o.push(';'); o.push_str("required_cic="); self.required_cic.show(o); o.push(';'); o.push_str("start_date="); self.start_date.show(o); o.push(';'); o.push_str("parent="); self.parent.show(o); o.push(';'); o.push_str("operand_raw="); self.operand_raw.show(o); o.push(';'); o.push_str("equipment="); self.equipment.show(o); o.push(';'); o.push('}') } }
impl Show for ProductionLicenseRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("ordinal="); self.ordinal.show(o); o.push(';'); o.push_str("variant="); self.variant.show(o); o.push(';'); o.push('}') } }
impl Show for ProductionLineConversionRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("line="); self.line.show(o); o.push(';'); o.push_str("ordinal="); self.ordinal.show(o); o.push(';'); o.push_str("source="); self.source.show(o); o.push(';'); o.push_str("state="); self.state.show(o); o.push(';'); o.push_str("latest_hour="); self.latest_hour.show(o); o.push(';'); o.push('}') } }
impl Show for ProductionLineModifiersRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("line="); self.line.show(o); o.push(';'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("variant="); self.variant.show(o); o.push(';'); o.push_str("organisation="); self.organisation.show(o); o.push(';'); o.push_str("kind="); self.kind.show(o); o.push(';'); o.push_str("active_factories="); self.active_factories.show(o); o.push(';'); o.push_str("resource_penalty_raw="); self.resource_penalty_raw.show(o); o.push(';'); o.push_str("organisation_dirty="); self.organisation_dirty.show(o); o.push(';'); o.push_str("conversion="); self.conversion.show(o); o.push(';'); o.push_str("licensed="); self.licensed.show(o); o.push(';'); o.push_str("conversion_output="); self.conversion_output.show(o); o.push(';'); o.push_str("refit_output="); self.refit_output.show(o); o.push(';'); o.push_str("naval_efficiency="); self.naval_efficiency.show(o); o.push(';'); o.push_str("naval_output="); self.naval_output.show(o); o.push(';'); o.push_str("bonuses="); self.bonuses.show(o); o.push(';'); o.push_str("factory_efficiencies="); self.factory_efficiencies.show(o); o.push(';'); o.push_str("converting="); self.converting.show(o); o.push(';'); o.push('}') } }
impl Show for ProductionLineOutputRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("line="); self.line.show(o); o.push(';'); o.push_str("ordinal="); self.ordinal.show(o); o.push(';'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("variant="); self.variant.show(o); o.push(';'); o.push_str("mio="); self.mio.show(o); o.push(';'); o.push_str("units="); self.units.show(o); o.push(';'); o.push_str("mio_credit="); self.mio_credit.show(o); o.push(';'); o.push_str("since_hour="); self.since_hour.show(o); o.push(';'); o.push_str("observed_since_creation="); self.observed_since_creation.show(o); o.push(';'); o.push_str("ended="); self.ended.show(o); o.push(';'); o.push_str("exact="); self.exact.show(o); o.push(';'); o.push_str("spent_raw="); self.spent_raw.show(o); o.push(';'); o.push_str("instant_raw="); self.instant_raw.show(o); o.push(';'); o.push_str("purpose="); self.purpose.show(o); o.push(';'); o.push('}') } }
impl Show for ProductionLineRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("handle="); self.handle.show(o); o.push(';'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("kind="); self.kind.show(o); o.push(';'); o.push_str("variant="); self.variant.show(o); o.push(';'); o.push_str("mio="); self.mio.show(o); o.push(';'); o.push_str("active_factories="); self.active_factories.show(o); o.push(';'); o.push_str("requested_factories="); self.requested_factories.show(o); o.push(';'); o.push_str("cost_raw="); self.cost_raw.show(o); o.push(';'); o.push_str("speed_raw="); self.speed_raw.show(o); o.push(';'); o.push_str("produced_raw="); self.produced_raw.show(o); o.push(';'); o.push_str("priority="); self.priority.show(o); o.push(';'); o.push_str("amount="); self.amount.show(o); o.push(';'); o.push_str("max_factories="); self.max_factories.show(o); o.push(';'); o.push_str("efficiency_raw="); self.efficiency_raw.show(o); o.push(';'); o.push('}') } }
impl Show for ProductionModifierTree { fn show(&self, o: &mut String) { o.push('{'); o.push_str("key="); self.key.show(o); o.push(';'); o.push_str("nodes="); self.nodes.show(o); o.push(';'); o.push_str("failure="); self.failure.show(o); o.push(';'); o.push('}') } }
impl Show for ProjectBreakthroughRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("owner="); self.owner.show(o); o.push(';'); o.push_str("specialization="); self.specialization.show(o); o.push(';'); o.push_str("points="); self.points.show(o); o.push(';'); o.push('}') } }
impl Show for ProjectContext { fn show(&self, o: &mut String) { o.push('{'); o.push_str("province="); self.province.show(o); o.push(';'); o.push_str("progress="); self.progress.show(o); o.push(';'); o.push_str("character_reference="); self.character_reference.show(o); o.push(';'); o.push_str("country_present="); self.country_present.show(o); o.push(';'); o.push_str("country_reference="); self.country_reference.show(o); o.push(';'); o.push_str("scientist_present="); self.scientist_present.show(o); o.push(';'); o.push_str("scientist_reference="); self.scientist_reference.show(o); o.push(';'); o.push_str("state_present="); self.state_present.show(o); o.push(';'); o.push_str("state_reference="); self.state_reference.show(o); o.push(';'); o.push('}') } }
impl Show for ProjectFacilityOperand { fn show(&self, o: &mut String) { o.push('{'); o.push_str("kind="); self.kind.show(o); o.push(';'); o.push_str("scientist="); self.scientist.show(o); o.push(';'); o.push_str("token="); self.token.show(o); o.push(';'); o.push_str("key="); self.key.show(o); o.push(';'); o.push_str("ordinal="); self.ordinal.show(o); o.push(';'); o.push_str("assignment="); self.assignment.show(o); o.push(';'); o.push_str("raw="); self.raw.show(o); o.push(';'); o.push('}') } }
impl Show for ProjectHistoryRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("owner="); self.owner.show(o); o.push(';'); o.push_str("project="); self.project.show(o); o.push(';'); o.push_str("ordinal="); self.ordinal.show(o); o.push(';'); o.push_str("prototype_reward_handle="); self.prototype_reward_handle.show(o); o.push(';'); o.push_str("option_handle="); self.option_handle.show(o); o.push(';'); o.push_str("date="); self.date.show(o); o.push(';'); o.push_str("context="); self.context.show(o); o.push(';'); o.push('}') } }
impl Show for ProjectProgramRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("id="); self.id.show(o); o.push(';'); o.push_str("owner="); self.owner.show(o); o.push(';'); o.push_str("province="); self.province.show(o); o.push(';'); o.push_str("active_project="); self.active_project.show(o); o.push(';'); o.push_str("scientist="); self.scientist.show(o); o.push(';'); o.push_str("unread_rewards="); self.unread_rewards.show(o); o.push(';'); o.push_str("building="); self.building.show(o); o.push(';'); o.push_str("assignments="); self.assignments.show(o); o.push(';'); o.push_str("facility="); self.facility.show(o); o.push(';'); o.push('}') } }
impl Show for ProjectRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("owner="); self.owner.show(o); o.push(';'); o.push_str("local_id="); self.local_id.show(o); o.push(';'); o.push_str("definition_id="); self.definition_id.show(o); o.push(';'); o.push_str("program_reference="); self.program_reference.show(o); o.push(';'); o.push_str("started="); self.started.show(o); o.push(';'); o.push_str("completed="); self.completed.show(o); o.push(';'); o.push_str("state="); self.state.show(o); o.push(';'); o.push_str("runtime="); self.runtime.show(o); o.push(';'); o.push('}') } }
impl Show for ProjectRuntime { fn show(&self, o: &mut String) { o.push('{'); o.push_str("pending_known="); self.pending_known.show(o); o.push(';'); o.push_str("pending_reward="); self.pending_reward.show(o); o.push(';'); o.push_str("pending_ordinal="); self.pending_ordinal.show(o); o.push(';'); o.push_str("variables="); self.variables.show(o); o.push(';'); o.push('}') } }
impl Show for ProjectScientistAssignment { fn show(&self, o: &mut String) { o.push('{'); o.push_str("scientist="); self.scientist.show(o); o.push(';'); o.push_str("target="); self.target.show(o); o.push(';'); o.push_str("current="); self.current.show(o); o.push(';'); o.push_str("timed="); self.timed.show(o); o.push(';'); o.push('}') } }
impl Show for ProjectState { fn show(&self, o: &mut String) { o.push('{'); o.push_str("current_offset="); self.current_offset.show(o); o.push(';'); o.push_str("state_enums="); self.state_enums.show(o); o.push(';'); o.push_str("not_completed="); self.not_completed.show(o); o.push(';'); o.push_str("phase_progress="); self.phase_progress.show(o); o.push(';'); o.push_str("phase_target="); self.phase_target.show(o); o.push(';'); o.push_str("prototype_progress="); self.prototype_progress.show(o); o.push(';'); o.push_str("iterations="); self.iterations.show(o); o.push(';'); o.push('}') } }
impl Show for ProjectVariable { fn show(&self, o: &mut String) { o.push('{'); o.push_str("name="); self.name.show(o); o.push(';'); o.push_str("value_raw="); self.value_raw.show(o); o.push(';'); o.push('}') } }
impl Show for ProjectVariableStore { fn show(&self, o: &mut String) { o.push('{'); o.push_str("seed="); self.seed.show(o); o.push(';'); o.push_str("entries="); self.entries.show(o); o.push(';'); o.push('}') } }
impl Show for PropagandaEffortRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("slot="); self.slot.show(o); o.push(';'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("sequence="); self.sequence.show(o); o.push(';'); o.push_str("stability="); self.stability.show(o); o.push(';'); o.push_str("war_support="); self.war_support.show(o); o.push(';'); o.push_str("derived_drift="); self.derived_drift.show(o); o.push(';'); o.push('}') } }
impl Show for ProvinceAttackInputs { fn show(&self, o: &mut String) { o.push('{'); o.push_str("sample_hour="); self.sample_hour.show(o); o.push(';'); o.push_str("fort_sum="); self.fort_sum.show(o); o.push(';'); o.push_str("land_bunker_effectiveness_factor="); self.land_bunker_effectiveness_factor.show(o); o.push(';'); o.push('}') } }
impl Show for ProvinceModifierEntry { fn show(&self, o: &mut String) { o.push('{'); o.push_str("key="); self.key.show(o); o.push(';'); o.push_str("value="); self.value.show(o); o.push(';'); o.push('}') } }
impl Show for ProvinceNameRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("province="); self.province.show(o); o.push(';'); o.push_str("name="); self.name.show(o); o.push(';'); o.push('}') } }
impl Show for ProvinceRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("id="); self.id.show(o); o.push(';'); o.push_str("state="); self.state.show(o); o.push(';'); o.push_str("owner="); self.owner.show(o); o.push(';'); o.push_str("controller="); self.controller.show(o); o.push(';'); o.push_str("victory_points="); self.victory_points.show(o); o.push(';'); o.push_str("fort_positive="); self.fort_positive.show(o); o.push(';'); o.push_str("move_gate="); self.move_gate.show(o); o.push(';'); o.push_str("port_sea="); self.port_sea.show(o); o.push(';'); o.push_str("attack="); self.attack.show(o); o.push(';'); o.push_str("selected_areas="); self.selected_areas.show(o); o.push(';'); o.push_str("fort_bunker="); self.fort_bunker.show(o); o.push(';'); o.push_str("controller_area="); self.controller_area.show(o); o.push(';'); o.push_str("owner_area="); self.owner_area.show(o); o.push(';'); o.push_str("area_node="); self.area_node.show(o); o.push(';'); o.push('}') } }
impl Show for ProvinceStaticModifier { fn show(&self, o: &mut String) { o.push('{'); o.push_str("name="); self.name.show(o); o.push(';'); o.push_str("days="); self.days.show(o); o.push(';'); o.push('}') } }
impl Show for ProvinceStaticModifiers { fn show(&self, o: &mut String) { o.push('{'); o.push_str("entries="); self.entries.show(o); o.push(';'); o.push('}') } }
impl Show for ProvinceSupplyRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("province="); self.province.show(o); o.push(';'); o.push_str("controller_index="); self.controller_index.show(o); o.push(';'); o.push_str("capital_country_index="); self.capital_country_index.show(o); o.push(';'); o.push_str("supply_node_level="); self.supply_node_level.show(o); o.push(';'); o.push_str("naval_base_level="); self.naval_base_level.show(o); o.push(';'); o.push_str("flags="); self.flags.show(o); o.push(';'); o.push('}') } }
impl Show for ProvinceTemperature { fn show(&self, o: &mut String) { o.push('{'); o.push_str("temperature="); self.temperature.show(o); o.push(';'); o.push_str("drift="); self.drift.show(o); o.push(';'); o.push_str("staged="); self.staged.show(o); o.push(';'); o.push_str("working="); self.working.show(o); o.push(';'); o.push('}') } }
impl Show for ProvinceUnitOrderRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("province="); self.province.show(o); o.push(';'); o.push_str("mixed="); self.mixed.show(o); o.push(';'); o.push_str("naval="); self.naval.show(o); o.push(';'); o.push('}') } }
impl Show for ProvinceWeatherModifiers { fn show(&self, o: &mut String) { o.push('{'); o.push_str("entries="); self.entries.show(o); o.push(';'); o.push('}') } }
impl Show for PurchaseContractRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("id="); self.id.show(o); o.push(';'); o.push_str("seller="); self.seller.show(o); o.push(';'); o.push_str("buyer="); self.buyer.show(o); o.push(';'); o.push_str("speed="); self.speed.show(o); o.push(';'); o.push_str("convoys_assigned="); self.convoys_assigned.show(o); o.push(';'); o.push_str("convoys_total="); self.convoys_total.show(o); o.push(';'); o.push_str("route_efficiency_sum_raw="); self.route_efficiency_sum_raw.show(o); o.push(';'); o.push_str("route_days="); self.route_days.show(o); o.push(';'); o.push_str("factory_cic_progress_raw="); self.factory_cic_progress_raw.show(o); o.push(';'); o.push_str("equipment_transfer_progress_raw="); self.equipment_transfer_progress_raw.show(o); o.push(';'); o.push_str("collected_raw="); self.collected_raw.show(o); o.push(';'); o.push_str("completed_deliveries="); self.completed_deliveries.show(o); o.push(';'); o.push('}') } }
impl Show for RadarCoverageRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("ordinal="); self.ordinal.show(o); o.push(';'); o.push_str("state="); self.state.show(o); o.push(';'); o.push_str("provinces="); self.provinces.show(o); o.push(';'); o.push_str("radius="); self.radius.show(o); o.push(';'); o.push('}') } }
impl Show for RaidAirScoreRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("region="); self.region.show(o); o.push(';'); o.push_str("friendly="); self.friendly.show(o); o.push(';'); o.push_str("enemy="); self.enemy.show(o); o.push(';'); o.push_str("impact="); self.impact.show(o); o.push(';'); o.push_str("friendly_missions="); self.friendly_missions.show(o); o.push(';'); o.push_str("enemy_missions="); self.enemy_missions.show(o); o.push(';'); o.push_str("air_spotting_scale="); self.air_spotting_scale.show(o); o.push(';'); o.push_str("menu="); self.menu.show(o); o.push(';'); o.push('}') } }
impl Show for RaidAirSiteRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("canonical_slot="); self.canonical_slot.show(o); o.push(';'); o.push_str("ordinal="); self.ordinal.show(o); o.push(';'); o.push_str("list="); self.list.show(o); o.push(';'); o.push_str("base="); self.base.show(o); o.push(';'); o.push_str("container_capacity_raw="); self.container_capacity_raw.show(o); o.push(';'); o.push('}') } }
impl Show for RaidCooldownRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("owner_slot="); self.owner_slot.show(o); o.push(';'); o.push_str("ordinal="); self.ordinal.show(o); o.push(';'); o.push_str("raid_type="); self.raid_type.show(o); o.push(';'); o.push_str("scope="); self.scope.show(o); o.push(';'); o.push_str("days="); self.days.show(o); o.push(';'); o.push('}') } }
impl Show for RaidCounterOperative { fn show(&self, o: &mut String) { o.push('{'); o.push_str("handle="); self.handle.show(o); o.push(';'); o.push_str("defense="); self.defense.show(o); o.push(';'); o.push_str("context="); self.context.show(o); o.push(';'); o.push('}') } }
impl Show for RaidCountryInputRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("canonical_slot="); self.canonical_slot.show(o); o.push(';'); o.push_str("volunteer_stockpile_planes="); self.volunteer_stockpile_planes.show(o); o.push(';'); o.push_str("air_range_factor="); self.air_range_factor.show(o); o.push(';'); o.push_str("naval_commando_range_factor="); self.naval_commando_range_factor.show(o); o.push(';'); o.push_str("autonomous="); self.autonomous.show(o); o.push(';'); o.push_str("convoy_reservations="); self.convoy_reservations.show(o); o.push(';'); o.push('}') } }
impl Show for RaidCountryRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("canonical_slot="); self.canonical_slot.show(o); o.push(';'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("eligible_types="); self.eligible_types.show(o); o.push(';'); o.push_str("used_types="); self.used_types.show(o); o.push(';'); o.push('}') } }
impl Show for RaidEquipmentRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("reference_type="); self.reference_type.show(o); o.push(';'); o.push_str("id="); self.id.show(o); o.push(';'); o.push_str("phase="); self.phase.show(o); o.push(';'); o.push_str("end_hour="); self.end_hour.show(o); o.push(';'); o.push_str("variants="); self.variants.show(o); o.push(';'); o.push_str("amounts="); self.amounts.show(o); o.push(';'); o.push_str("nukes="); self.nukes.show(o); o.push(';'); o.push_str("archetype_tokens="); self.archetype_tokens.show(o); o.push(';'); o.push_str("archetype_amounts="); self.archetype_amounts.show(o); o.push(';'); o.push('}') } }
impl Show for RaidFacilityRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("ordinal="); self.ordinal.show(o); o.push(';'); o.push_str("id="); self.id.show(o); o.push(';'); o.push_str("owner="); self.owner.show(o); o.push(';'); o.push_str("province="); self.province.show(o); o.push(';'); o.push_str("active_project="); self.active_project.show(o); o.push(';'); o.push_str("project_definition="); self.project_definition.show(o); o.push(';'); o.push('}') } }
impl Show for RaidIntelInputRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("strategic_present="); self.strategic_present.show(o); o.push(';'); o.push_str("country_defense="); self.country_defense.show(o); o.push(';'); o.push_str("defense_tree="); self.defense_tree.show(o); o.push(';'); o.push_str("crypto_strength="); self.crypto_strength.show(o); o.push(';'); o.push_str("operatives="); self.operatives.show(o); o.push(';'); o.push('}') } }
impl Show for RaidPathDispatcher { fn show(&self, o: &mut String) { match self { Self::Land => o.push_str("Land"), Self::Naval => o.push_str("Naval") } } }
impl Show for RaidPathDistanceRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("dispatcher="); self.dispatcher.show(o); o.push(';'); o.push_str("source="); self.source.show(o); o.push(';'); o.push_str("target="); self.target.show(o); o.push(';'); o.push_str("distance="); self.distance.show(o); o.push(';'); o.push_str("ok="); self.ok.show(o); o.push(';'); o.push('}') } }
impl Show for RaidPlayerAllowedTypeRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("allowed="); self.allowed.show(o); o.push(';'); o.push('}') } }
impl Show for RaidRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("reference_type="); self.reference_type.show(o); o.push(';'); o.push_str("id="); self.id.show(o); o.push(';'); o.push_str("parent_slot="); self.parent_slot.show(o); o.push(';'); o.push_str("ordinal="); self.ordinal.show(o); o.push(';'); o.push_str("phase="); self.phase.show(o); o.push(';'); o.push_str("outcome="); self.outcome.show(o); o.push(';'); o.push_str("source="); self.source.show(o); o.push(';'); o.push_str("show_for="); self.show_for.show(o); o.push(';'); o.push_str("unit="); self.unit.show(o); o.push(';'); o.push_str("air_wing="); self.air_wing.show(o); o.push(';'); o.push_str("travelled="); self.travelled.show(o); o.push(';'); o.push_str("preparation_hours="); self.preparation_hours.show(o); o.push(';'); o.push_str("end_hour="); self.end_hour.show(o); o.push(';'); o.push_str("completion_country="); self.completion_country.show(o); o.push(';'); o.push_str("completion_recorded="); self.completion_recorded.show(o); o.push(';'); o.push('}') } }
impl Show for RaidScope { fn show(&self, o: &mut String) { o.push('{'); o.push_str("province="); self.province.show(o); o.push(';'); o.push_str("state="); self.state.show(o); o.push(';'); o.push_str("leader_reference="); self.leader_reference.show(o); o.push(';'); o.push_str("leader_province="); self.leader_province.show(o); o.push(';'); o.push_str("building_type="); self.building_type.show(o); o.push(';'); o.push_str("building_location="); self.building_location.show(o); o.push(';'); o.push_str("building_flags="); self.building_flags.show(o); o.push(';'); o.push_str("building_country="); self.building_country.show(o); o.push(';'); o.push_str("leader_country="); self.leader_country.show(o); o.push(';'); o.push('}') } }
impl Show for RaidSource { fn show(&self, o: &mut String) { o.push('{'); o.push_str("kind="); self.kind.show(o); o.push(';'); o.push_str("kind_present="); self.kind_present.show(o); o.push(';'); o.push_str("province="); self.province.show(o); o.push(';'); o.push_str("ship_reference_type="); self.ship_reference_type.show(o); o.push(';'); o.push_str("ship_reference_id="); self.ship_reference_id.show(o); o.push(';'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("building_type="); self.building_type.show(o); o.push(';'); o.push_str("building_location="); self.building_location.show(o); o.push(';'); o.push_str("building_country="); self.building_country.show(o); o.push(';'); o.push('}') } }
impl Show for RaidSpeedInputRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("reference_type="); self.reference_type.show(o); o.push(';'); o.push_str("id="); self.id.show(o); o.push(';'); o.push_str("phase="); self.phase.show(o); o.push(';'); o.push_str("outcome="); self.outcome.show(o); o.push(';'); o.push_str("end_hour="); self.end_hour.show(o); o.push(';'); o.push_str("wing_max_speed="); self.wing_max_speed.show(o); o.push(';'); o.push_str("army_max_speed="); self.army_max_speed.show(o); o.push(';'); o.push_str("transport_speeds="); self.transport_speeds.show(o); o.push(';'); o.push_str("transport_from_country="); self.transport_from_country.show(o); o.push(';'); o.push_str("transport_fallback="); self.transport_fallback.show(o); o.push(';'); o.push_str("ace_present="); self.ace_present.show(o); o.push(';'); o.push_str("ace_alive="); self.ace_alive.show(o); o.push(';'); o.push_str("ace_speed="); self.ace_speed.show(o); o.push(';'); o.push_str("ace_type_speed="); self.ace_type_speed.show(o); o.push(';'); o.push_str("ace_wing_planes="); self.ace_wing_planes.show(o); o.push(';'); o.push_str("ace_owner="); self.ace_owner.show(o); o.push(';'); o.push_str("wing_country="); self.wing_country.show(o); o.push(';'); o.push('}') } }
impl Show for RaidTargetRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("reference_type="); self.reference_type.show(o); o.push(';'); o.push_str("id="); self.id.show(o); o.push(';'); o.push_str("scope="); self.scope.show(o); o.push(';'); o.push_str("raid_type="); self.raid_type.show(o); o.push(';'); o.push_str("detected="); self.detected.show(o); o.push(';'); o.push('}') } }
impl Show for RaidTargetStatusRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("ordinal="); self.ordinal.show(o); o.push(';'); o.push_str("valid="); self.valid.show(o); o.push(';'); o.push_str("scope="); self.scope.show(o); o.push(';'); o.push_str("detected="); self.detected.show(o); o.push(';'); o.push('}') } }
impl Show for RaidTooltipOperandRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("raid="); self.raid.show(o); o.push(';'); o.push_str("ordinal="); self.ordinal.show(o); o.push(';'); o.push_str("kind="); self.kind.show(o); o.push(';'); o.push_str("key="); self.key.show(o); o.push(';'); o.push_str("raw="); self.raw.show(o); o.push(';'); o.push('}') } }
impl Show for RailCooldownRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("province="); self.province.show(o); o.push(';'); o.push_str("cooldown_ticks="); self.cooldown_ticks.show(o); o.push(';'); o.push_str("building="); self.building.show(o); o.push(';'); o.push_str("selection="); self.selection.show(o); o.push(';'); o.push_str("selection_hour="); self.selection_hour.show(o); o.push(';'); o.push_str("building_bound="); self.building_bound.show(o); o.push(';'); o.push('}') } }
impl Show for RailEdgeRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("from="); self.from.show(o); o.push(';'); o.push_str("to="); self.to.show(o); o.push(';'); o.push_str("level="); self.level.show(o); o.push(';'); o.push('}') } }
impl Show for RailwayBuildingHealth { fn show(&self, o: &mut String) { o.push('{'); o.push_str("level="); self.level.show(o); o.push(';'); o.push_str("healthy="); self.healthy.show(o); o.push(';'); o.push_str("partial="); self.partial.show(o); o.push(';'); o.push('}') } }
impl Show for RailwayBuildingState { fn show(&self, o: &mut String) { o.push('{'); o.push_str("building="); self.building.show(o); o.push(';'); o.push('}') } }
impl Show for RailwayConstructionRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("id="); self.id.show(o); o.push(';'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("queue_ordinal="); self.queue_ordinal.show(o); o.push(';'); o.push_str("active_factories="); self.active_factories.show(o); o.push(';'); o.push_str("cost="); self.cost.show(o); o.push(';'); o.push_str("speed="); self.speed.show(o); o.push(';'); o.push_str("produced="); self.produced.show(o); o.push(';'); o.push_str("priority="); self.priority.show(o); o.push(';'); o.push_str("amount="); self.amount.show(o); o.push(';'); o.push_str("created_hour="); self.created_hour.show(o); o.push(';'); o.push_str("base_level="); self.base_level.show(o); o.push(';'); o.push_str("target_level="); self.target_level.show(o); o.push(';'); o.push_str("cancelled="); self.cancelled.show(o); o.push(';'); o.push_str("current_segment="); self.current_segment.show(o); o.push(';'); o.push_str("remaining_cost="); self.remaining_cost.show(o); o.push(';'); o.push_str("route="); self.route.show(o); o.push(';'); o.push('}') } }
impl Show for RailwayGunCounterInputRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("gun="); self.gun.show(o); o.push(';'); o.push_str("roster_owner="); self.roster_owner.show(o); o.push(';'); o.push_str("expeditionary_owner="); self.expeditionary_owner.show(o); o.push(';'); o.push_str("logical_owner="); self.logical_owner.show(o); o.push(';'); o.push_str("province="); self.province.show(o); o.push(';'); o.push_str("naval_transfer="); self.naval_transfer.show(o); o.push(';'); o.push_str("transfer_action_status="); self.transfer_action_status.show(o); o.push(';'); o.push_str("exiled="); self.exiled.show(o); o.push(';'); o.push_str("retreat="); self.retreat.show(o); o.push(';'); o.push_str("strategic_redeployment="); self.strategic_redeployment.show(o); o.push(';'); o.push_str("reference_entry_count="); self.reference_entry_count.show(o); o.push(';'); o.push_str("assignee_group="); self.assignee_group.show(o); o.push(';'); o.push_str("subunit_token="); self.subunit_token.show(o); o.push(';'); o.push_str("current_strength="); self.current_strength.show(o); o.push(';'); o.push_str("maximum_strength="); self.maximum_strength.show(o); o.push(';'); o.push_str("received_supply_ratio="); self.received_supply_ratio.show(o); o.push(';'); o.push_str("railway_building_level="); self.railway_building_level.show(o); o.push(';'); o.push_str("target="); self.target.show(o); o.push(';'); o.push_str("combat_role="); self.combat_role.show(o); o.push(';'); o.push_str("combat_province="); self.combat_province.show(o); o.push(';'); o.push_str("combat_count="); self.combat_count.show(o); o.push(';'); o.push_str("attacking="); self.attacking.show(o); o.push(';'); o.push_str("ordinary_path="); self.ordinary_path.show(o); o.push(';'); o.push_str("alternate_path="); self.alternate_path.show(o); o.push(';'); o.push_str("name="); self.name.show(o); o.push(';'); o.push_str("eta="); self.eta.show(o); o.push(';'); o.push_str("supply="); self.supply.show(o); o.push(';'); o.push_str("withdrawal="); self.withdrawal.show(o); o.push(';'); o.push_str("fresh="); self.fresh.show(o); o.push(';'); o.push_str("combat_references="); self.combat_references.show(o); o.push(';'); o.push_str("transport="); self.transport.show(o); o.push(';'); o.push_str("theatre="); self.theatre.show(o); o.push(';'); o.push_str("queued_actions="); self.queued_actions.show(o); o.push(';'); o.push('}') } }
impl Show for RailwayGunEtaOperands { fn show(&self, o: &mut String) { o.push('{'); o.push_str("numerator="); self.numerator.show(o); o.push(';'); o.push_str("current_speed="); self.current_speed.show(o); o.push(';'); o.push('}') } }
impl Show for RailwaySelectionInputs { fn show(&self, o: &mut String) { o.push('{'); o.push_str("levels="); self.levels.show(o); o.push(';'); o.push_str("pair_count="); self.pair_count.show(o); o.push(';'); o.push_str("building_level="); self.building_level.show(o); o.push(';'); o.push('}') } }
impl Show for RegionCombatWeather { fn show(&self, o: &mut String) { o.push('{'); o.push_str("army_attack_factor="); self.army_attack_factor.show(o); o.push(';'); o.push_str("breakthrough_factor="); self.breakthrough_factor.show(o); o.push(';'); o.push_str("army_speed_factor="); self.army_speed_factor.show(o); o.push(';'); o.push_str("army_attack_speed_factor="); self.army_attack_speed_factor.show(o); o.push(';'); o.push('}') } }
impl Show for RegionalConvoyEfficiencyRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("region="); self.region.show(o); o.push(';'); o.push_str("efficiency="); self.efficiency.show(o); o.push(';'); o.push('}') } }
impl Show for RelationLinkRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("target_index="); self.target_index.show(o); o.push(';'); o.push_str("links="); self.links.show(o); o.push(';'); o.push_str("transport_subject="); self.transport_subject.show(o); o.push(';'); o.push('}') } }
impl Show for RelationOpinionRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("owner_country="); self.owner_country.show(o); o.push(';'); o.push_str("target_country="); self.target_country.show(o); o.push(';'); o.push_str("opinion="); self.opinion.show(o); o.push(';'); o.push('}') } }
impl Show for RelationTupleRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("owner_country="); self.owner_country.show(o); o.push(';'); o.push_str("target_country="); self.target_country.show(o); o.push(';'); o.push_str("type_id="); self.type_id.show(o); o.push(';'); o.push_str("ordinal="); self.ordinal.show(o); o.push(';'); o.push_str("first_country="); self.first_country.show(o); o.push(';'); o.push_str("second_country="); self.second_country.show(o); o.push(';'); o.push_str("start_hour="); self.start_hour.show(o); o.push(';'); o.push_str("end_hour="); self.end_hour.show(o); o.push(';'); o.push_str("cancel="); self.cancel.show(o); o.push(';'); o.push_str("retired="); self.retired.show(o); o.push(';'); o.push('}') } }
impl Show for game_values::fuel_demand::RequestedOperand { fn show(&self, o: &mut String) { o.push('{'); o.push_str("raw="); self.raw.show(o); o.push(';'); o.push_str("present="); self.present.show(o); o.push(';'); o.push_str("effective="); self.effective.show(o); o.push(';'); o.push('}') } }
impl Show for ResearchAppliedBonusRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("index="); self.index.show(o); o.push(';'); o.push_str("ordinal="); self.ordinal.show(o); o.push(';'); o.push_str("technology_handle="); self.technology_handle.show(o); o.push(';'); o.push_str("id="); self.id.show(o); o.push(';'); o.push_str("resolved="); self.resolved.show(o); o.push(';'); o.push_str("name="); self.name.show(o); o.push(';'); o.push_str("ahead_reduction_raw="); self.ahead_reduction_raw.show(o); o.push(';'); o.push_str("speed_bonus_raw="); self.speed_bonus_raw.show(o); o.push(';'); o.push_str("cost_reduction_raw="); self.cost_reduction_raw.show(o); o.push(';'); o.push('}') } }
impl Show for ResearchInputRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("index="); self.index.show(o); o.push(';'); o.push_str("technology_handle="); self.technology_handle.show(o); o.push(';'); o.push_str("technology_present="); self.technology_present.show(o); o.push(';'); o.push_str("token="); self.token.show(o); o.push(';'); o.push_str("classifier="); self.classifier.show(o); o.push(';'); o.push_str("level="); self.level.show(o); o.push(';'); o.push_str("progress_raw="); self.progress_raw.show(o); o.push(';'); o.push_str("cost_raw="); self.cost_raw.show(o); o.push(';'); o.push_str("cost_scale_raw="); self.cost_scale_raw.show(o); o.push(';'); o.push_str("cost_debug="); self.cost_debug.show(o); o.push(';'); o.push_str("research_speed_raw="); self.research_speed_raw.show(o); o.push(';'); o.push_str("banked_days_raw="); self.banked_days_raw.show(o); o.push(';'); o.push_str("applied_days_raw="); self.applied_days_raw.show(o); o.push(';'); o.push_str("ahead_reduction_raw="); self.ahead_reduction_raw.show(o); o.push(';'); o.push_str("speed_bonus_raw="); self.speed_bonus_raw.show(o); o.push(';'); o.push_str("bonus_count="); self.bonus_count.show(o); o.push(';'); o.push_str("database_index="); self.database_index.show(o); o.push(';'); o.push('}') } }
impl Show for ResearchModifierRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("index="); self.index.show(o); o.push(';'); o.push_str("ordinal="); self.ordinal.show(o); o.push(';'); o.push_str("technology_handle="); self.technology_handle.show(o); o.push(';'); o.push_str("kind="); self.kind.show(o); o.push(';'); o.push_str("raw="); self.raw.show(o); o.push(';'); o.push_str("auxiliary="); self.auxiliary.show(o); o.push(';'); o.push_str("count="); self.count.show(o); o.push(';'); o.push_str("source_id="); self.source_id.show(o); o.push(';'); o.push_str("name="); self.name.show(o); o.push(';'); o.push('}') } }
impl Show for ResearchSlotRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("index="); self.index.show(o); o.push(';'); o.push_str("technology_handle="); self.technology_handle.show(o); o.push(';'); o.push_str("technology_present="); self.technology_present.show(o); o.push(';'); o.push_str("research_speed_raw="); self.research_speed_raw.show(o); o.push(';'); o.push_str("banked_days_raw="); self.banked_days_raw.show(o); o.push(';'); o.push_str("applied_days_raw="); self.applied_days_raw.show(o); o.push(';'); o.push_str("database_index="); self.database_index.show(o); o.push(';'); o.push('}') } }
impl Show for ResearchTechnologyRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("technology_handle="); self.technology_handle.show(o); o.push(';'); o.push_str("database_index="); self.database_index.show(o); o.push(';'); o.push_str("applied_bonus_count="); self.applied_bonus_count.show(o); o.push(';'); o.push_str("classifier="); self.classifier.show(o); o.push(';'); o.push_str("level="); self.level.show(o); o.push(';'); o.push_str("researched="); self.researched.show(o); o.push(';'); o.push_str("progress_raw="); self.progress_raw.show(o); o.push(';'); o.push_str("ahead_reduction_years_raw="); self.ahead_reduction_years_raw.show(o); o.push(';'); o.push('}') } }
impl Show for ReserveModifierBreakdownRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("kind="); self.kind.show(o); o.push(';'); o.push_str("owner="); self.owner.show(o); o.push(';'); o.push_str("nodes="); self.nodes.show(o); o.push(';'); o.push('}') } }
impl Show for ReserveModifierTreeRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("kind="); self.kind.show(o); o.push(';'); o.push_str("owner="); self.owner.show(o); o.push(';'); o.push_str("name="); self.name.show(o); o.push(';'); o.push_str("nodes="); self.nodes.show(o); o.push(';'); o.push('}') } }
impl Show for ReservedCountryIntelSample { fn show(&self, o: &mut String) { o.push('{'); o.push_str("sample_hour="); self.sample_hour.show(o); o.push(';'); o.push_str("vector_count="); self.vector_count.show(o); o.push(';'); o.push('}') } }
impl Show for ReservedCountryNamingRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("tag="); self.tag.show(o); o.push(';'); o.push_str("name_tag="); self.name_tag.show(o); o.push(';'); o.push_str("cosmetic_tag="); self.cosmetic_tag.show(o); o.push(';'); o.push_str("leader_ideology="); self.leader_ideology.show(o); o.push(';'); o.push_str("group="); self.group.show(o); o.push(';'); o.push_str("overlord="); self.overlord.show(o); o.push(';'); o.push_str("autonomy="); self.autonomy.show(o); o.push(';'); o.push_str("built="); self.built.show(o); o.push(';'); o.push_str("original_tag="); self.original_tag.show(o); o.push(';'); o.push_str("original_tag_reference="); self.original_tag_reference.show(o); o.push(';'); o.push_str("original_tag_buckets="); self.original_tag_buckets.show(o); o.push(';'); o.push_str("country_array="); self.country_array.show(o); o.push(';'); o.push_str("owned_state_count="); self.owned_state_count.show(o); o.push(';'); o.push_str("dynamic_tag_boundary="); self.dynamic_tag_boundary.show(o); o.push(';'); o.push_str("faction="); self.faction.show(o); o.push(';'); o.push_str("movement="); self.movement.show(o); o.push(';'); o.push_str("land_theatre_count="); self.land_theatre_count.show(o); o.push(';'); o.push_str("launch_sources="); self.launch_sources.show(o); o.push(';'); o.push_str("reverse_visibility="); self.reverse_visibility.show(o); o.push(';'); o.push_str("country_intel_sample="); self.country_intel_sample.show(o); o.push(';'); o.push_str("attack="); self.attack.show(o); o.push(';'); o.push_str("raw_country_observations="); self.raw_country_observations.show(o); o.push(';'); o.push_str("transport_mission_inputs="); self.transport_mission_inputs.show(o); o.push(';'); o.push('}') } }
impl Show for ReservedLaunchSources { fn show(&self, o: &mut String) { o.push('{'); o.push_str("sample_hour="); self.sample_hour.show(o); o.push(';'); o.push_str("naval_bases="); self.naval_bases.show(o); o.push(';'); o.push_str("owned_states="); self.owned_states.show(o); o.push(';'); o.push('}') } }
impl Show for ReservedNearestBaseRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("slot="); self.slot.show(o); o.push(';'); o.push_str("province="); self.province.show(o); o.push(';'); o.push_str("base="); self.base.show(o); o.push(';'); o.push('}') } }
impl Show for ReservedNearestNavyRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("slot="); self.slot.show(o); o.push(';'); o.push_str("present="); self.present.show(o); o.push(';'); o.push_str("provinces="); self.provinces.show(o); o.push(';'); o.push('}') } }
impl Show for ReservedReverseVisibilityInputs { fn show(&self, o: &mut String) { o.push('{'); o.push_str("sample_hour="); self.sample_hour.show(o); o.push(';'); o.push_str("cells="); self.cells.show(o); o.push(';'); o.push('}') } }
impl Show for ResourceDefinitionRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("id="); self.id.show(o); o.push(';'); o.push_str("token="); self.token.show(o); o.push(';'); o.push_str("active="); self.active.show(o); o.push(';'); o.push_str("factory_cost="); self.factory_cost.show(o); o.push(';'); o.push('}') } }
impl Show for ResourceExchangeRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("id="); self.id.show(o); o.push(';'); o.push_str("exporter="); self.exporter.show(o); o.push(';'); o.push_str("importer="); self.importer.show(o); o.push(';'); o.push_str("resource="); self.resource.show(o); o.push(';'); o.push_str("import_ordinal="); self.import_ordinal.show(o); o.push(';'); o.push_str("export_ordinal="); self.export_ordinal.show(o); o.push(';'); o.push_str("convoys_assigned="); self.convoys_assigned.show(o); o.push(';'); o.push_str("convoys_required="); self.convoys_required.show(o); o.push(';'); o.push_str("efficiency_a="); self.efficiency_a.show(o); o.push(';'); o.push_str("efficiency_b="); self.efficiency_b.show(o); o.push(';'); o.push_str("delivered="); self.delivered.show(o); o.push(';'); o.push_str("required_factories="); self.required_factories.show(o); o.push(';'); o.push_str("assigned_factories="); self.assigned_factories.show(o); o.push(';'); o.push_str("no_trade_influence="); self.no_trade_influence.show(o); o.push(';'); o.push_str("no_resources="); self.no_resources.show(o); o.push(';'); o.push('}') } }
impl Show for ResourceOriginRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("ordinal="); self.ordinal.show(o); o.push(';'); o.push_str("state="); self.state.show(o); o.push(';'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("list="); self.list.show(o); o.push(';'); o.push_str("efficiency="); self.efficiency.show(o); o.push(';'); o.push_str("route_factor="); self.route_factor.show(o); o.push(';'); o.push_str("local_resources_factor="); self.local_resources_factor.show(o); o.push(';'); o.push_str("bad="); self.bad.show(o); o.push(';'); o.push_str("convoys_assigned="); self.convoys_assigned.show(o); o.push(';'); o.push_str("convoys_required="); self.convoys_required.show(o); o.push(';'); o.push_str("convoys_base="); self.convoys_base.show(o); o.push(';'); o.push('}') } }
impl Show for ResourceRightRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("ordinal="); self.ordinal.show(o); o.push(';'); o.push_str("state="); self.state.show(o); o.push(';'); o.push_str("resource="); self.resource.show(o); o.push(';'); o.push_str("holder="); self.holder.show(o); o.push(';'); o.push('}') } }
impl Show for ReverseZeroVisibilityInputs { fn show(&self, o: &mut String) { o.push('{'); o.push_str("target="); self.target.show(o); o.push(';'); o.push_str("war="); self.war.show(o); o.push(';'); o.push_str("subject="); self.subject.show(o); o.push(';'); o.push_str("military_access="); self.military_access.show(o); o.push(';'); o.push('}') } }
impl Show for RiverRelationRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("owner="); self.owner.show(o); o.push(';'); o.push_str("controller="); self.controller.show(o); o.push(';'); o.push_str("entry="); self.entry.show(o); o.push(';'); o.push('}') } }
impl Show for RocketProductionOutputRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("variant="); self.variant.show(o); o.push(';'); o.push_str("spent_raw="); self.spent_raw.show(o); o.push(';'); o.push_str("instant_raw="); self.instant_raw.show(o); o.push(';'); o.push_str("since_hour="); self.since_hour.show(o); o.push(';'); o.push_str("exact="); self.exact.show(o); o.push(';'); o.push_str("ticks="); self.ticks.show(o); o.push(';'); o.push_str("inexact_ticks="); self.inexact_ticks.show(o); o.push(';'); o.push_str("unknown_design_ticks="); self.unknown_design_ticks.show(o); o.push(';'); o.push_str("unknown_country_ticks="); self.unknown_country_ticks.show(o); o.push(';'); o.push_str("units="); self.units.show(o); o.push(';'); o.push_str("units_exact="); self.units_exact.show(o); o.push(';'); o.push_str("deliveries="); self.deliveries.show(o); o.push(';'); o.push_str("inexact_deliveries="); self.inexact_deliveries.show(o); o.push(';'); o.push('}') } }
impl Show for game_values::script_flag::Row { fn show(&self, o: &mut String) { o.push('{'); o.push_str("token="); self.token.show(o); o.push(';'); o.push_str("set_hour="); self.set_hour.show(o); o.push(';'); o.push_str("value="); self.value.show(o); o.push(';'); o.push_str("remaining_days="); self.remaining_days.show(o); o.push(';'); o.push('}') } }
impl Show for ScientistDailyRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("character="); self.character.show(o); o.push(';'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("injury_days="); self.injury_days.show(o); o.push(';'); o.push_str("template_visibility="); self.template_visibility.show(o); o.push(';'); o.push_str("template_origin="); self.template_origin.show(o); o.push(';'); o.push('}') } }
impl Show for ScientistRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("character="); self.character.show(o); o.push(';'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("ordinal="); self.ordinal.show(o); o.push(';'); o.push_str("trait_count="); self.trait_count.show(o); o.push(';'); o.push_str("skill_count="); self.skill_count.show(o); o.push(';'); o.push_str("active="); self.active.show(o); o.push(';'); o.push('}') } }
impl Show for ScientistSkillRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("character="); self.character.show(o); o.push(';'); o.push_str("ordinal="); self.ordinal.show(o); o.push(';'); o.push_str("token="); self.token.show(o); o.push(';'); o.push_str("level="); self.level.show(o); o.push(';'); o.push_str("experience_raw="); self.experience_raw.show(o); o.push(';'); o.push('}') } }
impl Show for ScientistTemplateOrigin { fn show(&self, o: &mut String) { o.push('{'); o.push_str("file="); self.file.show(o); o.push(';'); o.push_str("line="); self.line.show(o); o.push(';'); o.push('}') } }
impl Show for ScriptFlagRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("scope_kind="); self.scope_kind.show(o); o.push(';'); o.push_str("scope_id="); self.scope_id.show(o); o.push(';'); o.push_str("token="); self.token.show(o); o.push(';'); o.push_str("set_hour="); self.set_hour.show(o); o.push(';'); o.push_str("value="); self.value.show(o); o.push(';'); o.push_str("remaining_days="); self.remaining_days.show(o); o.push(';'); o.push('}') } }
impl Show for ScriptVariableEntry { fn show(&self, o: &mut String) { o.push('{'); o.push_str("name="); self.name.show(o); o.push(';'); o.push_str("value_raw="); self.value_raw.show(o); o.push(';'); o.push('}') } }
impl Show for ScriptVariableNameRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("id="); self.id.show(o); o.push(';'); o.push_str("name="); self.name.show(o); o.push(';'); o.push('}') } }
impl Show for ScriptVariableValueRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("scope_kind="); self.scope_kind.show(o); o.push(';'); o.push_str("scope_id="); self.scope_id.show(o); o.push(';'); o.push_str("var_id="); self.var_id.show(o); o.push(';'); o.push_str("value_raw="); self.value_raw.show(o); o.push(';'); o.push('}') } }
impl Show for ScriptVariablesRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("scope_kind="); self.scope_kind.show(o); o.push(';'); o.push_str("scope_id="); self.scope_id.show(o); o.push(';'); o.push_str("entries="); self.entries.show(o); o.push(';'); o.push_str("seed="); self.seed.show(o); o.push(';'); o.push('}') } }
impl Show for SentVolunteerRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("ordinal="); self.ordinal.show(o); o.push(';'); o.push_str("division="); self.division.show(o); o.push(';'); o.push('}') } }
impl Show for SettledPeaceAction { fn show(&self, o: &mut String) { o.push('{'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("turn="); self.turn.show(o); o.push(';'); o.push_str("ordinal="); self.ordinal.show(o); o.push(';'); o.push_str("token="); self.token.show(o); o.push(';'); o.push_str("taker="); self.taker.show(o); o.push(';'); o.push_str("giver="); self.giver.show(o); o.push(';'); o.push_str("negotiator="); self.negotiator.show(o); o.push(';'); o.push_str("status="); self.status.show(o); o.push(';'); o.push_str("cost="); self.cost.show(o); o.push(';'); o.push_str("form="); self.form.show(o); o.push(';'); o.push_str("state="); self.state.show(o); o.push(';'); o.push_str("flags="); self.flags.show(o); o.push(';'); o.push_str("country_operand="); self.country_operand.show(o); o.push(';'); o.push_str("puppet_auxiliary="); self.puppet_auxiliary.show(o); o.push(';'); o.push_str("ship="); self.ship.show(o); o.push(';'); o.push_str("ratio="); self.ratio.show(o); o.push(';'); o.push_str("name_key="); self.name_key.show(o); o.push(';'); o.push_str("cached_name="); self.cached_name.show(o); o.push(';'); o.push('}') } }
impl Show for SettledPeaceSubject { fn show(&self, o: &mut String) { o.push('{'); o.push_str("overlord="); self.overlord.show(o); o.push(';'); o.push_str("subject="); self.subject.show(o); o.push(';'); o.push('}') } }
impl Show for SettledPeaceTransfer { fn show(&self, o: &mut String) { o.push('{'); o.push_str("state="); self.state.show(o); o.push(';'); o.push_str("taker="); self.taker.show(o); o.push(';'); o.push_str("automatic="); self.automatic.show(o); o.push(';'); o.push('}') } }
impl Show for ShipCounterInputs { fn show(&self, o: &mut String) { o.push('{'); o.push_str("roster_ordinal="); self.roster_ordinal.show(o); o.push(';'); o.push_str("definition_valid="); self.definition_valid.show(o); o.push(';'); o.push_str("carrier_air_base="); self.carrier_air_base.show(o); o.push(';'); o.push_str("maximum_strength="); self.maximum_strength.show(o); o.push(';'); o.push_str("anti_air_base="); self.anti_air_base.show(o); o.push(';'); o.push_str("maximum_organisation="); self.maximum_organisation.show(o); o.push(';'); o.push_str("positive_equipment_flags="); self.positive_equipment_flags.show(o); o.push(';'); o.push('}') } }
impl Show for ShipModelRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("ship="); self.ship.show(o); o.push(';'); o.push_str("variant="); self.variant.show(o); o.push(';'); o.push_str("hull_sprite="); self.hull_sprite.show(o); o.push(';'); o.push_str("fallback_sprite="); self.fallback_sprite.show(o); o.push(';'); o.push_str("model_number="); self.model_number.show(o); o.push(';'); o.push_str("formation_flags="); self.formation_flags.show(o); o.push(';'); o.push_str("counter="); self.counter.show(o); o.push(';'); o.push_str("subunit_index="); self.subunit_index.show(o); o.push(';'); o.push_str("strike="); self.strike.show(o); o.push(';'); o.push_str("hull_variant="); self.hull_variant.show(o); o.push(';'); o.push_str("has_criticals="); self.has_criticals.show(o); o.push(';'); o.push_str("air_capacity_kind="); self.air_capacity_kind.show(o); o.push(';'); o.push_str("naval_power="); self.naval_power.show(o); o.push(';'); o.push('}') } }
impl Show for ShipNamingOperands { fn show(&self, o: &mut String) { o.push('{'); o.push_str("kind="); self.kind.show(o); o.push(';'); o.push_str("order="); self.order.show(o); o.push(';'); o.push_str("ordered="); self.ordered.show(o); o.push(';'); o.push_str("override_name="); self.override_name.show(o); o.push(';'); o.push_str("programmatic="); self.programmatic.show(o); o.push(';'); o.push_str("equipment="); self.equipment.show(o); o.push(';'); o.push('}') } }
impl Show for ShipRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("name="); self.name.show(o); o.push(';'); o.push_str("naming="); self.naming.show(o); o.push(';'); o.push_str("required_manpower="); self.required_manpower.show(o); o.push(';'); o.push_str("id="); self.id.show(o); o.push(';'); o.push_str("task_force="); self.task_force.show(o); o.push(';'); o.push_str("strength="); self.strength.show(o); o.push(';'); o.push_str("organisation="); self.organisation.show(o); o.push(';'); o.push_str("experience="); self.experience.show(o); o.push(';'); o.push_str("category="); self.category.show(o); o.push(';'); o.push_str("sunk_convoys="); self.sunk_convoys.show(o); o.push(';'); o.push_str("class_id="); self.class_id.show(o); o.push(';'); o.push_str("acquired_manpower="); self.acquired_manpower.show(o); o.push(';'); o.push('}') } }
impl Show for SimulationFeatureRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("dlc_mask="); self.dlc_mask.show(o); o.push(';'); o.push_str("human_ai="); self.human_ai.show(o); o.push(';'); o.push_str("state_array_len="); self.state_array_len.show(o); o.push(';'); o.push_str("weather_suspend="); self.weather_suspend.show(o); o.push(';'); o.push_str("instant_decisions="); self.instant_decisions.show(o); o.push(';'); o.push_str("runtime_scalars="); self.runtime_scalars.show(o); o.push(';'); o.push_str("movement_defines="); self.movement_defines.show(o); o.push(';'); o.push('}') } }
impl Show for SliceReadRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("table="); self.table.show(o); o.push(';'); o.push_str("owner="); self.owner.show(o); o.push(';'); o.push_str("sample_hour="); self.sample_hour.show(o); o.push(';'); o.push('}') } }
impl Show for game_values::modifier_breakdown::SourceValue { fn show(&self, o: &mut String) { o.push('{'); o.push_str("key="); self.key.show(o); o.push(';'); o.push_str("raw="); self.raw.show(o); o.push(';'); o.push('}') } }
impl Show for SparseBytes { fn show(&self, o: &mut String) { o.push('{'); o.push_str("len="); self.len.show(o); o.push(';'); o.push_str("runs="); self.runs.show(o); o.push(';'); o.push('}') } }
impl Show for SpottingLanes { fn show(&self, o: &mut String) { match self { Self::Copied(a) => { o.push_str("Copied"); a.show(o) }, Self::CountryIntel => o.push_str("CountryIntel") } } }
impl Show for SpottingNavyIntel { fn show(&self, o: &mut String) { o.push('{'); o.push_str("owner_raw_id="); self.owner_raw_id.show(o); o.push(';'); o.push_str("owner_slot="); self.owner_slot.show(o); o.push(';'); o.push_str("signed_count="); self.signed_count.show(o); o.push(';'); o.push_str("lanes="); self.lanes.show(o); o.push(';'); o.push('}') } }
impl Show for StateAssignedManpowerRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("controller="); self.controller.show(o); o.push(';'); o.push_str("occupied="); self.occupied.show(o); o.push(';'); o.push_str("state="); self.state.show(o); o.push(';'); o.push_str("ordinal="); self.ordinal.show(o); o.push(';'); o.push_str("source_country="); self.source_country.show(o); o.push(';'); o.push_str("amount="); self.amount.show(o); o.push(';'); o.push('}') } }
impl Show for StateBaseResourceRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("state="); self.state.show(o); o.push(';'); o.push_str("resource="); self.resource.show(o); o.push(';'); o.push_str("ordinal="); self.ordinal.show(o); o.push(';'); o.push_str("amount="); self.amount.show(o); o.push(';'); o.push('}') } }
impl Show for StateBuildingInputRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("state="); self.state.show(o); o.push(';'); o.push_str("owner="); self.owner.show(o); o.push(';'); o.push_str("controller="); self.controller.show(o); o.push(';'); o.push_str("extra_shared_slots="); self.extra_shared_slots.show(o); o.push(';'); o.push_str("local_building_slots="); self.local_building_slots.show(o); o.push(';'); o.push_str("local_building_slots_factor="); self.local_building_slots_factor.show(o); o.push(';'); o.push_str("global_building_slots="); self.global_building_slots.show(o); o.push(';'); o.push_str("global_building_slots_factor="); self.global_building_slots_factor.show(o); o.push(';'); o.push_str("local_factories="); self.local_factories.show(o); o.push(';'); o.push_str("local_factory_energy_consumption="); self.local_factory_energy_consumption.show(o); o.push(';'); o.push_str("local_factory_energy_consumption_per_infrastructure="); self.local_factory_energy_consumption_per_infrastructure.show(o); o.push(';'); o.push_str("factory_energy_consumption="); self.factory_energy_consumption.show(o); o.push(';'); o.push_str("factory_energy_factor="); self.factory_energy_factor.show(o); o.push(';'); o.push('}') } }
impl Show for StateCoreRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("state="); self.state.show(o); o.push(';'); o.push_str("cores="); self.cores.show(o); o.push(';'); o.push_str("claims="); self.claims.show(o); o.push(';'); o.push_str("strategic_locations="); self.strategic_locations.show(o); o.push(';'); o.push_str("province_strategic_locations="); self.province_strategic_locations.show(o); o.push(';'); o.push('}') } }
impl Show for StateDynamicModifierRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("state="); self.state.show(o); o.push(';'); o.push_str("ordinal="); self.ordinal.show(o); o.push(';'); o.push_str("token="); self.token.show(o); o.push(';'); o.push_str("scope_country="); self.scope_country.show(o); o.push(';'); o.push_str("scope_state="); self.scope_state.show(o); o.push(';'); o.push('}') } }
impl Show for StateFlagRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("state="); self.state.show(o); o.push(';'); o.push_str("demilitarized="); self.demilitarized.show(o); o.push(';'); o.push_str("border_conflict_active="); self.border_conflict_active.show(o); o.push(';'); o.push_str("border_conflict_countries="); self.border_conflict_countries.show(o); o.push(';'); o.push('}') } }
impl Show for StateGarrisonRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("controller="); self.controller.show(o); o.push(';'); o.push_str("occupied="); self.occupied.show(o); o.push(';'); o.push_str("state="); self.state.show(o); o.push(';'); o.push_str("required_manpower="); self.required_manpower.show(o); o.push(';'); o.push_str("strength_ratio="); self.strength_ratio.show(o); o.push(';'); o.push_str("garrison_required="); self.garrison_required.show(o); o.push(';'); o.push_str("serialized_flag="); self.serialized_flag.show(o); o.push(';'); o.push_str("equipment="); self.equipment.show(o); o.push(';'); o.push('}') } }
impl Show for StateInfrastructure { fn show(&self, o: &mut String) { o.push('{'); o.push_str("building_type="); self.building_type.show(o); o.push(';'); o.push_str("level="); self.level.show(o); o.push(';'); o.push_str("maximum="); self.maximum.show(o); o.push(';'); o.push('}') } }
impl Show for StateMovementTerms { fn show(&self, o: &mut String) { o.push('{'); o.push_str("army_speed="); self.army_speed.show(o); o.push(';'); o.push_str("attack_speed="); self.attack_speed.show(o); o.push(';'); o.push_str("relation_speed="); self.relation_speed.show(o); o.push(';'); o.push_str("branch="); self.branch.show(o); o.push(';'); o.push('}') } }
impl Show for StateOccupationLawRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("controller="); self.controller.show(o); o.push(';'); o.push_str("occupied="); self.occupied.show(o); o.push(';'); o.push_str("state="); self.state.show(o); o.push(';'); o.push_str("name="); self.name.show(o); o.push(';'); o.push('}') } }
impl Show for StateResistanceRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("state="); self.state.show(o); o.push(';'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("level="); self.level.show(o); o.push(';'); o.push_str("speed="); self.speed.show(o); o.push(';'); o.push_str("compliance="); self.compliance.show(o); o.push(';'); o.push_str("compliance_speed="); self.compliance_speed.show(o); o.push(';'); o.push_str("active="); self.active.show(o); o.push(';'); o.push_str("hover="); self.hover.show(o); o.push(';'); o.push_str("modifier_sources="); self.modifier_sources.show(o); o.push(';'); o.push_str("map="); self.map.show(o); o.push(';'); o.push('}') } }
impl Show for StateResourceInputRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("local_manpower="); self.local_manpower.show(o); o.push(';'); o.push_str("local_noncore_manpower="); self.local_noncore_manpower.show(o); o.push(';'); o.push_str("recruitment_add="); self.recruitment_add.show(o); o.push(';'); o.push_str("recruitment_factor="); self.recruitment_factor.show(o); o.push(';'); o.push_str("state="); self.state.show(o); o.push(';'); o.push_str("gate="); self.gate.show(o); o.push(';'); o.push_str("global_factor="); self.global_factor.show(o); o.push(';'); o.push_str("origin="); self.origin.show(o); o.push(';'); o.push_str("infrastructure_level="); self.infrastructure_level.show(o); o.push(';'); o.push_str("infrastructure_modifier="); self.infrastructure_modifier.show(o); o.push(';'); o.push_str("supply_route="); self.supply_route.show(o); o.push(';'); o.push('}') } }
impl Show for StateResourceRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("state="); self.state.show(o); o.push(';'); o.push_str("resource="); self.resource.show(o); o.push(';'); o.push_str("pool="); self.pool.show(o); o.push(';'); o.push_str("additive="); self.additive.show(o); o.push(';'); o.push_str("factor="); self.factor.show(o); o.push(';'); o.push_str("cost="); self.cost.show(o); o.push(';'); o.push('}') } }
impl Show for StateRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("infrastructure="); self.infrastructure.show(o); o.push(';'); o.push_str("id="); self.id.show(o); o.push(';'); o.push_str("owner="); self.owner.show(o); o.push(';'); o.push_str("controller="); self.controller.show(o); o.push(';'); o.push_str("movement_infrastructure="); self.movement_infrastructure.show(o); o.push(';'); o.push_str("manpower_available="); self.manpower_available.show(o); o.push(';'); o.push_str("manpower_locked="); self.manpower_locked.show(o); o.push(';'); o.push_str("custom_name="); self.custom_name.show(o); o.push(';'); o.push_str("owner_name="); self.owner_name.show(o); o.push(';'); o.push_str("continent="); self.continent.show(o); o.push(';'); o.push_str("railway_infrastructure="); self.railway_infrastructure.show(o); o.push(';'); o.push_str("population="); self.population.show(o); o.push(';'); o.push_str("best_vp_index="); self.best_vp_index.show(o); o.push(';'); o.push_str("single_controller="); self.single_controller.show(o); o.push(';'); o.push_str("category="); self.category.show(o); o.push(';'); o.push_str("marked_owners="); self.marked_owners.show(o); o.push(';'); o.push('}') } }
impl Show for StateTemporaryResourceRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("state="); self.state.show(o); o.push(';'); o.push_str("resource="); self.resource.show(o); o.push(';'); o.push_str("amount="); self.amount.show(o); o.push(';'); o.push('}') } }
impl Show for StateVisibilityRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("state="); self.state.show(o); o.push(';'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("network_modifier="); self.network_modifier.show(o); o.push(';'); o.push('}') } }
impl Show for StationedUnitRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("theatre="); self.theatre.show(o); o.push(';'); o.push_str("ordinal="); self.ordinal.show(o); o.push(';'); o.push_str("unit="); self.unit.show(o); o.push(';'); o.push('}') } }
impl Show for StockpileArchetypeRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("canonical_slot="); self.canonical_slot.show(o); o.push(';'); o.push_str("archetype="); self.archetype.show(o); o.push(';'); o.push_str("units="); self.units.show(o); o.push(';'); o.push('}') } }
impl Show for StockpileRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("ordinal="); self.ordinal.show(o); o.push(';'); o.push_str("variant_handle="); self.variant_handle.show(o); o.push(';'); o.push_str("amount_raw="); self.amount_raw.show(o); o.push(';'); o.push('}') } }
impl Show for game_values::strategic_action::StrategicAction { fn show(&self, o: &mut String) { match self { Self::Unreached => o.push_str("Unreached"), Self::Available(a) => { o.push_str("Available"); a.show(o) }, Self::Withheld(a) => { o.push_str("Withheld"); a.show(o) } } } }
impl Show for game_values::strategic_action::StrategicActionFailure { fn show(&self, o: &mut String) { match self { Self::Owner => o.push_str("Owner"), Self::CountryModifier => o.push_str("CountryModifier"), Self::CurrentState => o.push_str("CurrentState"), Self::StateModifier => o.push_str("StateModifier"), Self::Friendly => o.push_str("Friendly"), Self::FriendlyStateModifier => o.push_str("FriendlyStateModifier") } } }
impl Show for StrategicOperativeRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("mission_rosters="); self.mission_rosters.show(o); o.push(';'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("slot="); self.slot.show(o); o.push(';'); o.push_str("mission_activity="); self.mission_activity.show(o); o.push(';'); o.push_str("operation_activity="); self.operation_activity.show(o); o.push(';'); o.push_str("trade_influence="); self.trade_influence.show(o); o.push(';'); o.push_str("diplomatic_pressure="); self.diplomatic_pressure.show(o); o.push(';'); o.push('}') } }
impl Show for game_values::strategic_action::StrategicRedeploymentInputs { fn show(&self, o: &mut String) { o.push('{'); o.push_str("country_modifier="); self.country_modifier.show(o); o.push(';'); o.push_str("state_modifier="); self.state_modifier.show(o); o.push(';'); o.push_str("friendly_state_modifier="); self.friendly_state_modifier.show(o); o.push(';'); o.push('}') } }
impl Show for StrategicRegionWeightRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("region="); self.region.show(o); o.push(';'); o.push_str("weight="); self.weight.show(o); o.push(';'); o.push('}') } }
impl Show for SubjectRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("overlord="); self.overlord.show(o); o.push(';'); o.push_str("subject="); self.subject.show(o); o.push(';'); o.push_str("start_hour="); self.start_hour.show(o); o.push(';'); o.push_str("end_hour="); self.end_hour.show(o); o.push(';'); o.push_str("cancel="); self.cancel.show(o); o.push(';'); o.push_str("autonomy_ratio="); self.autonomy_ratio.show(o); o.push(';'); o.push_str("state="); self.state.show(o); o.push(';'); o.push('}') } }
impl Show for SubunitAdjuster { fn show(&self, o: &mut String) { o.push('{'); o.push_str("attack="); self.attack.show(o); o.push(';'); o.push_str("defence="); self.defence.show(o); o.push(';'); o.push_str("movement="); self.movement.show(o); o.push(';'); o.push('}') } }
impl Show for SubunitAdjusters { fn show(&self, o: &mut String) { o.push('{'); o.push_str("fixed="); self.fixed.show(o); o.push(';'); o.push_str("terrain="); self.terrain.show(o); o.push(';'); o.push('}') } }
impl Show for SubunitDesign { fn show(&self, o: &mut String) { o.push('{'); o.push_str("stats="); self.stats.show(o); o.push(';'); o.push_str("transport="); self.transport.show(o); o.push(';'); o.push_str("fuel_factor="); self.fuel_factor.show(o); o.push(';'); o.push_str("combat_width="); self.combat_width.show(o); o.push(';'); o.push_str("group="); self.group.show(o); o.push(';'); o.push_str("types="); self.types.show(o); o.push(';'); o.push_str("affects_speed="); self.affects_speed.show(o); o.push(';'); o.push_str("requirements="); self.requirements.show(o); o.push(';'); o.push_str("essentials="); self.essentials.show(o); o.push(';'); o.push_str("categories="); self.categories.show(o); o.push(';'); o.push_str("battalion_mults="); self.battalion_mults.show(o); o.push(';'); o.push_str("fill_weights="); self.fill_weights.show(o); o.push(';'); o.push('}') } }
impl Show for SubunitDesignRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("scope="); self.scope.show(o); o.push(';'); o.push_str("token="); self.token.show(o); o.push(';'); o.push_str("design="); self.design.show(o); o.push(';'); o.push_str("listing="); self.listing.show(o); o.push(';'); o.push_str("cost_modifier="); self.cost_modifier.show(o); o.push(';'); o.push_str("adjusters="); self.adjusters.show(o); o.push(';'); o.push('}') } }
impl Show for SubunitListing { fn show(&self, o: &mut String) { o.push('{'); o.push_str("ordinal="); self.ordinal.show(o); o.push(';'); o.push_str("unlocked="); self.unlocked.show(o); o.push(';'); o.push_str("module_needs="); self.module_needs.show(o); o.push(';'); o.push('}') } }
impl Show for SubunitModuleNeed { fn show(&self, o: &mut String) { o.push('{'); o.push_str("group="); self.group.show(o); o.push(';'); o.push_str("token="); self.token.show(o); o.push(';'); o.push_str("amount="); self.amount.show(o); o.push(';'); o.push('}') } }
impl Show for SunkConvoyRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("month="); self.month.show(o); o.push(';'); o.push_str("killer_country="); self.killer_country.show(o); o.push(';'); o.push_str("owner_country="); self.owner_country.show(o); o.push(';'); o.push_str("convoys="); self.convoys.show(o); o.push(';'); o.push_str("ordinal="); self.ordinal.show(o); o.push(';'); o.push('}') } }
impl Show for SunkShipEntry { fn show(&self, o: &mut String) { o.push('{'); o.push_str("ship_name="); self.ship_name.show(o); o.push(';'); o.push_str("attribution_name="); self.attribution_name.show(o); o.push(';'); o.push_str("class_name="); self.class_name.show(o); o.push(';'); o.push_str("attribution_class_name="); self.attribution_class_name.show(o); o.push(';'); o.push_str("victim_country="); self.victim_country.show(o); o.push(';'); o.push_str("attacker_country="); self.attacker_country.show(o); o.push(';'); o.push_str("sink_hour="); self.sink_hour.show(o); o.push(';'); o.push_str("class_token="); self.class_token.show(o); o.push(';'); o.push_str("attribution_class_token="); self.attribution_class_token.show(o); o.push(';'); o.push_str("attribution_class_present="); self.attribution_class_present.show(o); o.push(';'); o.push_str("model_level="); self.model_level.show(o); o.push(';'); o.push_str("victim_equipment_variant="); self.victim_equipment_variant.show(o); o.push(';'); o.push_str("damage_source_reference="); self.damage_source_reference.show(o); o.push(';'); o.push_str("province="); self.province.show(o); o.push(';'); o.push_str("province_present="); self.province_present.show(o); o.push(';'); o.push_str("battle="); self.battle.show(o); o.push(';'); o.push_str("cause_record="); self.cause_record.show(o); o.push(';'); o.push_str("assisted_kill="); self.assisted_kill.show(o); o.push(';'); o.push('}') } }
impl Show for SunkShipsRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("entries="); self.entries.show(o); o.push(';'); o.push('}') } }
impl Show for SupplyNodeRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("index="); self.index.show(o); o.push(';'); o.push_str("province="); self.province.show(o); o.push(';'); o.push_str("kind="); self.kind.show(o); o.push(';'); o.push_str("flag="); self.flag.show(o); o.push(';'); o.push_str("available="); self.available.show(o); o.push(';'); o.push_str("consumed="); self.consumed.show(o); o.push(';'); o.push_str("parent="); self.parent.show(o); o.push(';'); o.push_str("route_from="); self.route_from.show(o); o.push(';'); o.push_str("route_to="); self.route_to.show(o); o.push(';'); o.push_str("break_after="); self.break_after.show(o); o.push(';'); o.push_str("path="); self.path.show(o); o.push(';'); o.push('}') } }
impl Show for TaskForceCounterInputRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("task_force="); self.task_force.show(o); o.push(';'); o.push_str("is_in_regions="); self.is_in_regions.show(o); o.push(';'); o.push_str("running_away="); self.running_away.show(o); o.push(';'); o.push_str("engagement_rule="); self.engagement_rule.show(o); o.push(';'); o.push_str("mission_region_count="); self.mission_region_count.show(o); o.push(';'); o.push_str("bombardment_region="); self.bombardment_region.show(o); o.push(';'); o.push_str("repair_parent="); self.repair_parent.show(o); o.push(';'); o.push_str("detached_activity="); self.detached_activity.show(o); o.push(';'); o.push_str("repair_last_mission="); self.repair_last_mission.show(o); o.push(';'); o.push_str("received_supply_ratio="); self.received_supply_ratio.show(o); o.push(';'); o.push_str("attached_headquarters="); self.attached_headquarters.show(o); o.push(';'); o.push_str("name="); self.name.show(o); o.push(';'); o.push_str("supply="); self.supply.show(o); o.push(';'); o.push_str("port_mission="); self.port_mission.show(o); o.push(';'); o.push('}') } }
impl Show for TaskForceMapMotionRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("task_force="); self.task_force.show(o); o.push(';'); o.push_str("target="); self.target.show(o); o.push(';'); o.push_str("combat_role="); self.combat_role.show(o); o.push(';'); o.push_str("path="); self.path.show(o); o.push(';'); o.push_str("alternate_path="); self.alternate_path.show(o); o.push(';'); o.push_str("movement_numerator="); self.movement_numerator.show(o); o.push(';'); o.push_str("retreat="); self.retreat.show(o); o.push(';'); o.push_str("withdrawal="); self.withdrawal.show(o); o.push(';'); o.push_str("naval_transfer="); self.naval_transfer.show(o); o.push(';'); o.push_str("combat_links="); self.combat_links.show(o); o.push(';'); o.push_str("fresh="); self.fresh.show(o); o.push(';'); o.push('}') } }
impl Show for TaskForceMissionRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("task_force="); self.task_force.show(o); o.push(';'); o.push_str("owner="); self.owner.show(o); o.push(';'); o.push_str("current_region="); self.current_region.show(o); o.push(';'); o.push_str("regions="); self.regions.show(o); o.push(';'); o.push('}') } }
impl Show for TaskForceRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("id="); self.id.show(o); o.push(';'); o.push_str("fleet="); self.fleet.show(o); o.push(';'); o.push_str("roster_owner="); self.roster_owner.show(o); o.push(';'); o.push_str("logical_owner="); self.logical_owner.show(o); o.push(';'); o.push_str("expeditionary_owner="); self.expeditionary_owner.show(o); o.push(';'); o.push_str("province="); self.province.show(o); o.push(';'); o.push_str("mission="); self.mission.show(o); o.push(';'); o.push_str("route_count="); self.route_count.show(o); o.push(';'); o.push_str("combat_references="); self.combat_references.show(o); o.push(';'); o.push('}') } }
impl Show for TechSharingGroupRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("id="); self.id.show(o); o.push(';'); o.push_str("base_bonus="); self.base_bonus.show(o); o.push(';'); o.push_str("member_count="); self.member_count.show(o); o.push(';'); o.push('}') } }
impl Show for TechSharingMemberRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("group="); self.group.show(o); o.push(';'); o.push_str("ordinal="); self.ordinal.show(o); o.push(';'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("bonus="); self.bonus.show(o); o.push(';'); o.push('}') } }
impl Show for game_values::industrial_organisations::Technology { fn show(&self, o: &mut String) { o.push('{'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("handle="); self.handle.show(o); o.push(';'); o.push_str("index="); self.index.show(o); o.push(';'); o.push_str("token="); self.token.show(o); o.push(';'); o.push('}') } }
impl Show for TechnologyDefinitionRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("technology_handle="); self.technology_handle.show(o); o.push(';'); o.push_str("database_index="); self.database_index.show(o); o.push(';'); o.push_str("year="); self.year.show(o); o.push(';'); o.push_str("max_level="); self.max_level.show(o); o.push(';'); o.push_str("research_cost_raw="); self.research_cost_raw.show(o); o.push(';'); o.push_str("id="); self.id.show(o); o.push(';'); o.push('}') } }
impl Show for TemperatureContentRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("slot="); self.slot.show(o); o.push(';'); o.push_str("content="); self.content.show(o); o.push(';'); o.push('}') } }
impl Show for TemperatureFactPeriod { fn show(&self, o: &mut String) { o.push('{'); o.push_str("start="); self.start.show(o); o.push(';'); o.push_str("end="); self.end.show(o); o.push(';'); o.push_str("minimum="); self.minimum.show(o); o.push(';'); o.push_str("maximum="); self.maximum.show(o); o.push(';'); o.push('}') } }
impl Show for TemperatureFactProvince { fn show(&self, o: &mut String) { o.push('{'); o.push_str("active="); self.active.show(o); o.push(';'); o.push_str("neighbours="); self.neighbours.show(o); o.push(';'); o.push_str("region="); self.region.show(o); o.push(';'); o.push_str("terrain="); self.terrain.show(o); o.push(';'); o.push_str("terrain_refusal="); self.terrain_refusal.show(o); o.push(';'); o.push('}') } }
impl Show for TemperatureFactRegion { fn show(&self, o: &mut String) { o.push('{'); o.push_str("region="); self.region.show(o); o.push(';'); o.push_str("periods="); self.periods.show(o); o.push(';'); o.push_str("refusal="); self.refusal.show(o); o.push(';'); o.push('}') } }
impl Show for TemperatureFactSettings { fn show(&self, o: &mut String) { o.push('{'); o.push_str("variation="); self.variation.show(o); o.push(';'); o.push_str("max_change="); self.max_change.show(o); o.push(';'); o.push_str("smoothing="); self.smoothing.show(o); o.push(';'); o.push_str("change_smoothing="); self.change_smoothing.show(o); o.push(';'); o.push_str("provinces_per_update="); self.provinces_per_update.show(o); o.push(';'); o.push_str("terrain="); self.terrain.show(o); o.push(';'); o.push('}') } }
impl Show for TemperatureFactTerrain { fn show(&self, o: &mut String) { o.push('{'); o.push_str("terrain="); self.terrain.show(o); o.push(';'); o.push_str("value="); self.value.show(o); o.push(';'); o.push('}') } }
impl Show for TemperatureFacts { fn show(&self, o: &mut String) { o.push('{'); o.push_str("provinces="); self.provinces.show(o); o.push(';'); o.push_str("regions="); self.regions.show(o); o.push(';'); o.push_str("settings="); self.settings.show(o); o.push(';'); o.push('}') } }
impl Show for TemperaturePass { fn show(&self, o: &mut String) { o.push('{'); o.push_str("anchor="); self.anchor.show(o); o.push(';'); o.push_str("cursor="); self.cursor.show(o); o.push(';'); o.push_str("anchor_seed="); self.anchor_seed.show(o); o.push(';'); o.push_str("hours="); self.hours.show(o); o.push(';'); o.push_str("witness="); self.witness.show(o); o.push(';'); o.push('}') } }
impl Show for TemplateCell { fn show(&self, o: &mut String) { o.push('{'); o.push_str("token="); self.token.show(o); o.push(';'); o.push_str("local="); self.local.show(o); o.push(';'); o.push_str("occupied="); self.occupied.show(o); o.push(';'); o.push('}') } }
impl Show for TemplateDisplayName { fn show(&self, o: &mut String) { o.push('{'); o.push_str("sample_hour="); self.sample_hour.show(o); o.push(';'); o.push_str("value="); self.value.show(o); o.push(';'); o.push('}') } }
impl Show for TemplateGrid { fn show(&self, o: &mut String) { o.push('{'); o.push_str("columns="); self.columns.show(o); o.push(';'); o.push_str("rows="); self.rows.show(o); o.push(';'); o.push_str("cells="); self.cells.show(o); o.push(';'); o.push('}') } }
impl Show for TemplateGrids { fn show(&self, o: &mut String) { o.push('{'); o.push_str("regiments="); self.regiments.show(o); o.push(';'); o.push_str("support="); self.support.show(o); o.push(';'); o.push_str("regimental_support="); self.regimental_support.show(o); o.push(';'); o.push('}') } }
impl Show for TemplateHqContext { fn show(&self, o: &mut String) { o.push('{'); o.push_str("target="); self.target.show(o); o.push(';'); o.push_str("deployed="); self.deployed.show(o); o.push(';'); o.push_str("queued="); self.queued.show(o); o.push(';'); o.push_str("deployment="); self.deployment.show(o); o.push(';'); o.push_str("equipment="); self.equipment.show(o); o.push(';'); o.push_str("required="); self.required.show(o); o.push(';'); o.push('}') } }
impl Show for TemplateLayout { fn show(&self, o: &mut String) { o.push('{'); o.push_str("regiments="); self.regiments.show(o); o.push(';'); o.push_str("support="); self.support.show(o); o.push(';'); o.push_str("regimental_support="); self.regimental_support.show(o); o.push(';'); o.push('}') } }
impl Show for TemplateSettings { fn show(&self, o: &mut String) { o.push('{'); o.push_str("roster_ordinal="); self.roster_ordinal.show(o); o.push(';'); o.push_str("names_group="); self.names_group.show(o); o.push(';'); o.push_str("priority="); self.priority.show(o); o.push(';'); o.push_str("is_army_hq="); self.is_army_hq.show(o); o.push(';'); o.push_str("locked="); self.locked.show(o); o.push(';'); o.push_str("obsolete="); self.obsolete.show(o); o.push(';'); o.push_str("obsolete_change_date="); self.obsolete_change_date.show(o); o.push(';'); o.push_str("force_allow_recruiting="); self.force_allow_recruiting.show(o); o.push(';'); o.push_str("allow_new_equipment="); self.allow_new_equipment.show(o); o.push(';'); o.push_str("allow_foreign_equipment="); self.allow_foreign_equipment.show(o); o.push(';'); o.push_str("parent="); self.parent.show(o); o.push(';'); o.push_str("creator_country="); self.creator_country.show(o); o.push(';'); o.push_str("origin_type="); self.origin_type.show(o); o.push(';'); o.push_str("fake_intel="); self.fake_intel.show(o); o.push(';'); o.push_str("division_cap="); self.division_cap.show(o); o.push(';'); o.push_str("equipment_niche="); self.equipment_niche.show(o); o.push(';'); o.push_str("role="); self.role.show(o); o.push(';'); o.push_str("ai_role="); self.ai_role.show(o); o.push(';'); o.push_str("ai_role_fallback="); self.ai_role_fallback.show(o); o.push(';'); o.push_str("total_manpower="); self.total_manpower.show(o); o.push(';'); o.push_str("command_power_cost="); self.command_power_cost.show(o); o.push(';'); o.push_str("training_time="); self.training_time.show(o); o.push(';'); o.push_str("forbidden_equipment="); self.forbidden_equipment.show(o); o.push(';'); o.push('}') } }
impl Show for TemplateSubunit { fn show(&self, o: &mut String) { o.push('{'); o.push_str("token="); self.token.show(o); o.push(';'); o.push_str("local="); self.local.show(o); o.push(';'); o.push_str("count="); self.count.show(o); o.push(';'); o.push('}') } }
impl Show for TerrainSpeed { fn show(&self, o: &mut String) { o.push('{'); o.push_str("terrain="); self.terrain.show(o); o.push(';'); o.push_str("modifier="); self.modifier.show(o); o.push(';'); o.push('}') } }
impl Show for TheatreAreaRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("theatre="); self.theatre.show(o); o.push(';'); o.push_str("ordinal="); self.ordinal.show(o); o.push(';'); o.push_str("representative="); self.representative.show(o); o.push(';'); o.push_str("provinces="); self.provinces.show(o); o.push(';'); o.push('}') } }
impl Show for ThreatCountryAggregateRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("country_slot="); self.country_slot.show(o); o.push(';'); o.push_str("total_raw="); self.total_raw.show(o); o.push(';'); o.push('}') } }
impl Show for ThreatSourceRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("ordinal="); self.ordinal.show(o); o.push(';'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("second_country="); self.second_country.show(o); o.push(';'); o.push_str("current_raw="); self.current_raw.show(o); o.push(';'); o.push_str("final_raw="); self.final_raw.show(o); o.push(';'); o.push_str("daily_raw="); self.daily_raw.show(o); o.push(';'); o.push_str("date="); self.date.show(o); o.push(';'); o.push_str("reason="); self.reason.show(o); o.push(';'); o.push('}') } }
impl Show for TimedIdeaRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("ordinal="); self.ordinal.show(o); o.push(';'); o.push_str("token="); self.token.show(o); o.push(';'); o.push_str("days="); self.days.show(o); o.push(';'); o.push('}') } }
impl Show for TradeInfluence { fn show(&self, o: &mut String) { o.push('{'); o.push_str("owner="); self.owner.show(o); o.push(';'); o.push_str("value="); self.value.show(o); o.push(';'); o.push('}') } }
impl Show for TradeRouteRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("class="); self.class.show(o); o.push(';'); o.push_str("other="); self.other.show(o); o.push(';'); o.push_str("kind="); self.kind.show(o); o.push(';'); o.push_str("from="); self.from.show(o); o.push(';'); o.push_str("to="); self.to.show(o); o.push(';'); o.push_str("path="); self.path.show(o); o.push(';'); o.push_str("source_state="); self.source_state.show(o); o.push(';'); o.push_str("destination_state="); self.destination_state.show(o); o.push(';'); o.push('}') } }
impl Show for TrainAllocation { fn show(&self, o: &mut String) { o.push('{'); o.push_str("variant="); self.variant.show(o); o.push(';'); o.push_str("count="); self.count.show(o); o.push(';'); o.push('}') } }
impl Show for TrainInventoryRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("node_count="); self.node_count.show(o); o.push(';'); o.push_str("allocations="); self.allocations.show(o); o.push(';'); o.push_str("controller_access="); self.controller_access.show(o); o.push(';'); o.push_str("allocated_trucks="); self.allocated_trucks.show(o); o.push(';'); o.push_str("required_trucks_raw="); self.required_trucks_raw.show(o); o.push(';'); o.push_str("required_trains="); self.required_trains.show(o); o.push(';'); o.push('}') } }
impl Show for TransportAirAce { fn show(&self, o: &mut String) { o.push('{'); o.push_str("assigned_aircraft="); self.assigned_aircraft.show(o); o.push(';'); o.push_str("modifiers="); self.modifiers.show(o); o.push(';'); o.push_str("type_modifiers="); self.type_modifiers.show(o); o.push(';'); o.push_str("owner_effectiveness="); self.owner_effectiveness.show(o); o.push(';'); o.push_str("combat="); self.combat.show(o); o.push(';'); o.push('}') } }
impl Show for TransportAirCombatModifier { fn show(&self, o: &mut String) { o.push('{'); o.push_str("lane="); self.lane.show(o); o.push(';'); o.push_str("raw="); self.raw.show(o); o.push(';'); o.push('}') } }
impl Show for TransportAirEnvironment { fn show(&self, o: &mut String) { o.push('{'); o.push_str("weather="); self.weather.show(o); o.push(';'); o.push_str("night_factor="); self.night_factor.show(o); o.push(';'); o.push_str("night="); self.night.show(o); o.push(';'); o.push_str("target_region="); self.target_region.show(o); o.push(';'); o.push('}') } }
impl Show for TransportAirMission { fn show(&self, o: &mut String) { o.push('{'); o.push_str("wing="); self.wing.show(o); o.push(';'); o.push_str("current_type="); self.current_type.show(o); o.push(';'); o.push_str("aircraft="); self.aircraft.show(o); o.push(';'); o.push_str("disruption="); self.disruption.show(o); o.push(';'); o.push_str("detection_13="); self.detection_13.show(o); o.push(';'); o.push_str("detection_14="); self.detection_14.show(o); o.push(';'); o.push_str("normalization="); self.normalization.show(o); o.push(';'); o.push('}') } }
impl Show for TransportAirModifiers { fn show(&self, o: &mut String) { o.push('{'); o.push_str("direct="); self.direct.show(o); o.push(';'); o.push_str("positive="); self.positive.show(o); o.push(';'); o.push_str("effective="); self.effective.show(o); o.push(';'); o.push('}') } }
impl Show for TransportAirNormalization { fn show(&self, o: &mut String) { o.push('{'); o.push_str("attack="); self.attack.show(o); o.push(';'); o.push_str("defence="); self.defence.show(o); o.push(';'); o.push_str("speed="); self.speed.show(o); o.push(';'); o.push_str("enabled_missions="); self.enabled_missions.show(o); o.push(';'); o.push_str("wing="); self.wing.show(o); o.push(';'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("ace="); self.ace.show(o); o.push(';'); o.push_str("environment="); self.environment.show(o); o.push(';'); o.push_str("night_stat="); self.night_stat.show(o); o.push(';'); o.push_str("base_region="); self.base_region.show(o); o.push(';'); o.push_str("carrier_mission="); self.carrier_mission.show(o); o.push(';'); o.push('}') } }
impl Show for TransportAirRegion { fn show(&self, o: &mut String) { o.push('{'); o.push_str("region="); self.region.show(o); o.push(';'); o.push_str("count="); self.count.show(o); o.push(';'); o.push_str("missions="); self.missions.show(o); o.push(';'); o.push('}') } }
impl Show for TransportAirRegionRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("root="); self.root.show(o); o.push(';'); o.push_str("ordinal="); self.ordinal.show(o); o.push(';'); o.push_str("region="); self.region.show(o); o.push(';'); o.push('}') } }
impl Show for TransportAirRootRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("ordinal="); self.ordinal.show(o); o.push(';'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("slot="); self.slot.show(o); o.push(';'); o.push_str("present="); self.present.show(o); o.push(';'); o.push_str("regions="); self.regions.show(o); o.push(';'); o.push_str("factors="); self.factors.show(o); o.push(';'); o.push('}') } }
impl Show for TransportLedgerRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("navy="); self.navy.show(o); o.push(';'); o.push_str("region="); self.region.show(o); o.push(';'); o.push_str("occurrences="); self.occurrences.show(o); o.push(';'); o.push('}') } }
impl Show for TransportMissionReceiver { fn show(&self, o: &mut String) { o.push('{'); o.push_str("task_force="); self.task_force.show(o); o.push(';'); o.push_str("mission_owner="); self.mission_owner.show(o); o.push(';'); o.push_str("logical_owner="); self.logical_owner.show(o); o.push(';'); o.push_str("in_regions="); self.in_regions.show(o); o.push(';'); o.push_str("combat_references="); self.combat_references.show(o); o.push(';'); o.push_str("combined_detection="); self.combined_detection.show(o); o.push(';'); o.push_str("detection_cache="); self.detection_cache.show(o); o.push(';'); o.push_str("received_supply_ratio="); self.received_supply_ratio.show(o); o.push(';'); o.push_str("risk="); self.risk.show(o); o.push(';'); o.push('}') } }
impl Show for TransportNavalEdge { fn show(&self, o: &mut String) { o.push('{'); o.push_str("to="); self.to.show(o); o.push(';'); o.push_str("flags="); self.flags.show(o); o.push(';'); o.push_str("unrestricted="); self.unrestricted.show(o); o.push(';'); o.push_str("rules="); self.rules.show(o); o.push(';'); o.push('}') } }
impl Show for TransportNavalRegion { fn show(&self, o: &mut String) { o.push('{'); o.push_str("position="); self.position.show(o); o.push(';'); o.push_str("edges="); self.edges.show(o); o.push(';'); o.push('}') } }
impl Show for TransportNavyRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("ordinal="); self.ordinal.show(o); o.push(';'); o.push_str("slot="); self.slot.show(o); o.push(';'); o.push_str("present="); self.present.show(o); o.push(';'); o.push_str("region_slots="); self.region_slots.show(o); o.push(';'); o.push_str("ledgers="); self.ledgers.show(o); o.push(';'); o.push_str("access_modes="); self.access_modes.show(o); o.push(';'); o.push('}') } }
impl Show for TransportRadarCounts { fn show(&self, o: &mut String) { o.push('{'); o.push_str("signed_count="); self.signed_count.show(o); o.push(';'); o.push_str("counts="); self.counts.show(o); o.push(';'); o.push('}') } }
impl Show for TransportReceiverRisk { fn show(&self, o: &mut String) { o.push('{'); o.push_str("coordination="); self.coordination.show(o); o.push(';'); o.push_str("spotting_chance="); self.spotting_chance.show(o); o.push(';'); o.push_str("night_spotting_chance="); self.night_spotting_chance.show(o); o.push(';'); o.push_str("visibility="); self.visibility.show(o); o.push(';'); o.push_str("speed_base="); self.speed_base.show(o); o.push(';'); o.push_str("speed_modifier="); self.speed_modifier.show(o); o.push(';'); o.push_str("terrain_class="); self.terrain_class.show(o); o.push(';'); o.push_str("stats="); self.stats.show(o); o.push(';'); o.push_str("roster_owner="); self.roster_owner.show(o); o.push(';'); o.push_str("location="); self.location.show(o); o.push(';'); o.push_str("region="); self.region.show(o); o.push(';'); o.push_str("location_controller="); self.location_controller.show(o); o.push(';'); o.push_str("detached_activity="); self.detached_activity.show(o); o.push(';'); o.push_str("ship_count="); self.ship_count.show(o); o.push(';'); o.push_str("targeted_spotting_modifier="); self.targeted_spotting_modifier.show(o); o.push(';'); o.push_str("actual_terrain_speed="); self.actual_terrain_speed.show(o); o.push(';'); o.push('}') } }
impl Show for TransportReceiverRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("receiver="); self.receiver.show(o); o.push(';'); o.push('}') } }
impl Show for TransportReceiverShips { fn show(&self, o: &mut String) { o.push('{'); o.push_str("task_force="); self.task_force.show(o); o.push(';'); o.push_str("count="); self.count.show(o); o.push(';'); o.push_str("ships="); self.ships.show(o); o.push(';'); o.push('}') } }
impl Show for TransportRiskShip { fn show(&self, o: &mut String) { o.push('{'); o.push_str("ship="); self.ship.show(o); o.push(';'); o.push_str("class="); self.class.show(o); o.push(';'); o.push_str("formation_flags="); self.formation_flags.show(o); o.push(';'); o.push_str("positive_equipment_flags="); self.positive_equipment_flags.show(o); o.push(';'); o.push_str("carrier_air_base="); self.carrier_air_base.show(o); o.push(';'); o.push('}') } }
impl Show for TransportRiskShipsRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("receiver="); self.receiver.show(o); o.push(';'); o.push('}') } }
impl Show for TransportSearchRegionRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("ordinal="); self.ordinal.show(o); o.push(';'); o.push_str("region="); self.region.show(o); o.push(';'); o.push('}') } }
impl Show for TransportSpottingOwnerRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("owner_slot="); self.owner_slot.show(o); o.push(';'); o.push_str("occurrence="); self.occurrence.show(o); o.push(';'); o.push_str("owner_raw_id="); self.owner_raw_id.show(o); o.push(';'); o.push_str("target_owned_states="); self.target_owned_states.show(o); o.push(';'); o.push_str("radar="); self.radar.show(o); o.push(';'); o.push_str("navy_intel="); self.navy_intel.show(o); o.push(';'); o.push('}') } }
impl Show for TransportSpottingRegion { fn show(&self, o: &mut String) { o.push('{'); o.push_str("region_id="); self.region_id.show(o); o.push(';'); o.push_str("runtime_slot="); self.runtime_slot.show(o); o.push(';'); o.push_str("signed_province_count="); self.signed_province_count.show(o); o.push(';'); o.push_str("sample="); self.sample.show(o); o.push(';'); o.push_str("weather_detection="); self.weather_detection.show(o); o.push(';'); o.push_str("air_environment="); self.air_environment.show(o); o.push(';'); o.push('}') } }
impl Show for TransportSpottingRegionRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("ordinal="); self.ordinal.show(o); o.push(';'); o.push_str("region="); self.region.show(o); o.push(';'); o.push('}') } }
impl Show for TransportSubjectAccess { fn show(&self, o: &mut String) { o.push('{'); o.push_str("sample_hour="); self.sample_hour.show(o); o.push(';'); o.push_str("complete_owner="); self.complete_owner.show(o); o.push(';'); o.push_str("target_raw="); self.target_raw.show(o); o.push(';'); o.push_str("subject="); self.subject.show(o); o.push(';'); o.push('}') } }
impl Show for TransportTaskForceStats { fn show(&self, o: &mut String) { o.push('{'); o.push_str("detection_138="); self.detection_138.show(o); o.push(';'); o.push_str("visibility_148="); self.visibility_148.show(o); o.push(';'); o.push_str("visibility_150="); self.visibility_150.show(o); o.push(';'); o.push_str("carrier_detection_160="); self.carrier_detection_160.show(o); o.push(';'); o.push('}') } }
impl Show for UnitBonusGrant { fn show(&self, o: &mut String) { o.push('{'); o.push_str("category_token="); self.category_token.show(o); o.push(';'); o.push_str("add="); self.add.show(o); o.push(';'); o.push_str("display_as_percentage="); self.display_as_percentage.show(o); o.push(';'); o.push_str("stats="); self.stats.show(o); o.push(';'); o.push('}') } }
impl Show for UnitBonusStat { fn show(&self, o: &mut String) { o.push('{'); o.push_str("selector="); self.selector.show(o); o.push(';'); o.push_str("value_raw="); self.value_raw.show(o); o.push(';'); o.push('}') } }
impl Show for UnitBonusTarget { fn show(&self, o: &mut String) { o.push('{'); o.push_str("category="); self.category.show(o); o.push(';'); o.push_str("token="); self.token.show(o); o.push(';'); o.push_str("combat_width_raw="); self.combat_width_raw.show(o); o.push(';'); o.push_str("stats="); self.stats.show(o); o.push(';'); o.push_str("grants="); self.grants.show(o); o.push(';'); o.push('}') } }
impl Show for UnitCombatReference { fn show(&self, o: &mut String) { o.push('{'); o.push_str("combat="); self.combat.show(o); o.push(';'); o.push_str("kind="); self.kind.show(o); o.push(';'); o.push('}') } }
impl Show for UnitCombatReferences { fn show(&self, o: &mut String) { o.push('{'); o.push_str("sample_hour="); self.sample_hour.show(o); o.push(';'); o.push_str("entries="); self.entries.show(o); o.push(';'); o.push('}') } }
impl Show for UnitIntelRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("unit="); self.unit.show(o); o.push(';'); o.push_str("ordinal="); self.ordinal.show(o); o.push(';'); o.push_str("viewer="); self.viewer.show(o); o.push(';'); o.push_str("level="); self.level.show(o); o.push(';'); o.push('}') } }
impl Show for UnitLeaderRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("reference_type="); self.reference_type.show(o); o.push(';'); o.push_str("id="); self.id.show(o); o.push(';'); o.push_str("character_type="); self.character_type.show(o); o.push(';'); o.push_str("character_id="); self.character_id.show(o); o.push(';'); o.push_str("category="); self.category.show(o); o.push(';'); o.push_str("experience="); self.experience.show(o); o.push(';'); o.push_str("kind="); self.kind.show(o); o.push(';'); o.push_str("skill_status="); self.skill_status.show(o); o.push(';'); o.push_str("skill_valid="); self.skill_valid.show(o); o.push(';'); o.push_str("skill_level="); self.skill_level.show(o); o.push(';'); o.push_str("skill_required_experience="); self.skill_required_experience.show(o); o.push(';'); o.push_str("skill_category="); self.skill_category.show(o); o.push(';'); o.push_str("components="); self.components.show(o); o.push(';'); o.push_str("inherited_text_a="); self.inherited_text_a.show(o); o.push(';'); o.push_str("inherited_text_b="); self.inherited_text_b.show(o); o.push(';'); o.push_str("owner="); self.owner.show(o); o.push(';'); o.push_str("captured="); self.captured.show(o); o.push(';'); o.push_str("visibility_choice="); self.visibility_choice.show(o); o.push(';'); o.push_str("template_visibility="); self.template_visibility.show(o); o.push(';'); o.push_str("exile_country="); self.exile_country.show(o); o.push(';'); o.push_str("codename="); self.codename.show(o); o.push(';'); o.push_str("formation_reference="); self.formation_reference.show(o); o.push(';'); o.push_str("visible_state="); self.visible_state.show(o); o.push(';'); o.push_str("visible_origin="); self.visible_origin.show(o); o.push(';'); o.push_str("deployment_command_power="); self.deployment_command_power.show(o); o.push(';'); o.push('}') } }
impl Show for UnitLeaderTraitExperienceRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("leader_reference="); self.leader_reference.show(o); o.push(';'); o.push_str("list="); self.list.show(o); o.push(';'); o.push_str("ordinal="); self.ordinal.show(o); o.push(';'); o.push_str("token_id="); self.token_id.show(o); o.push(';'); o.push_str("definition_ordinal="); self.definition_ordinal.show(o); o.push(';'); o.push_str("experience="); self.experience.show(o); o.push(';'); o.push('}') } }
impl Show for UnitLeaderTraitRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("leader_reference="); self.leader_reference.show(o); o.push(';'); o.push_str("ordinal="); self.ordinal.show(o); o.push(';'); o.push_str("token_id="); self.token_id.show(o); o.push(';'); o.push_str("definition_ordinal="); self.definition_ordinal.show(o); o.push(';'); o.push_str("token="); self.token.show(o); o.push(';'); o.push('}') } }
impl Show for UnitSupplyDemand { fn show(&self, o: &mut String) { o.push('{'); o.push_str("count="); self.count.show(o); o.push(';'); o.push_str("value="); self.value.show(o); o.push(';'); o.push('}') } }
impl Show for UnitSupplyInputs { fn show(&self, o: &mut String) { o.push('{'); o.push_str("asked="); self.asked.show(o); o.push(';'); o.push_str("received="); self.received.show(o); o.push(';'); o.push_str("from_state="); self.from_state.show(o); o.push(';'); o.push_str("air_drops="); self.air_drops.show(o); o.push(';'); o.push_str("disruption="); self.disruption.show(o); o.push(';'); o.push_str("division_demand="); self.division_demand.show(o); o.push(';'); o.push_str("airplane_demand="); self.airplane_demand.show(o); o.push(';'); o.push_str("ship_demand="); self.ship_demand.show(o); o.push(';'); o.push_str("origins="); self.origins.show(o); o.push(';'); o.push('}') } }
impl Show for UnitSupplyOrigin { fn show(&self, o: &mut String) { o.push('{'); o.push_str("province="); self.province.show(o); o.push(';'); o.push_str("requested="); self.requested.show(o); o.push(';'); o.push_str("received="); self.received.show(o); o.push(';'); o.push('}') } }
impl Show for game_values::industrial_organisations::Variable { fn show(&self, o: &mut String) { o.push('{'); o.push_str("name="); self.name.show(o); o.push(';'); o.push_str("value_raw="); self.value_raw.show(o); o.push(';'); o.push('}') } }
impl Show for VariantBonusSnapshotRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("id="); self.id.show(o); o.push(';'); o.push_str("source="); self.source.show(o); o.push(';'); o.push_str("trait_name="); self.trait_name.show(o); o.push(';'); o.push('}') } }
impl Show for game_values::equipment::VariantBonusSource { fn show(&self, o: &mut String) { o.push('{'); o.push_str("named="); self.named.show(o); o.push(';'); o.push_str("idea="); self.idea.show(o); o.push(';'); o.push_str("idea_token="); self.idea_token.show(o); o.push(';'); o.push_str("stats="); self.stats.show(o); o.push(';'); o.push_str("terrain_attrition="); self.terrain_attrition.show(o); o.push(';'); o.push_str("trait_name="); self.trait_name.show(o); o.push(';'); o.push('}') } }
impl Show for VariantChangeRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("sequence="); self.sequence.show(o); o.push(';'); o.push_str("hour="); self.hour.show(o); o.push(';'); o.push_str("variant="); self.variant.show(o); o.push(';'); o.push_str("flags="); self.flags.show(o); o.push(';'); o.push_str("scalar="); self.scalar.show(o); o.push(';'); o.push_str("sources="); self.sources.show(o); o.push(';'); o.push_str("organisation="); self.organisation.show(o); o.push(';'); o.push_str("removed="); self.removed.show(o); o.push(';'); o.push_str("snapshot="); self.snapshot.show(o); o.push(';'); o.push_str("failure="); self.failure.show(o); o.push(';'); o.push('}') } }
impl Show for VariantDefinitionRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("id="); self.id.show(o); o.push(';'); o.push_str("equipment_token="); self.equipment_token.show(o); o.push(';'); o.push_str("creator_link="); self.creator_link.show(o); o.push(';'); o.push_str("origin_link="); self.origin_link.show(o); o.push(';'); o.push_str("append_variant_name="); self.append_variant_name.show(o); o.push(';'); o.push_str("obsolete="); self.obsolete.show(o); o.push(';'); o.push_str("classifier_flags="); self.classifier_flags.show(o); o.push(';'); o.push_str("mission_mask="); self.mission_mask.show(o); o.push(';'); o.push_str("display_name="); self.display_name.show(o); o.push(';'); o.push_str("variant_name="); self.variant_name.show(o); o.push(';'); o.push_str("explicit_entity="); self.explicit_entity.show(o); o.push(';'); o.push_str("archetype_token="); self.archetype_token.show(o); o.push(';'); o.push_str("icon_active="); self.icon_active.show(o); o.push(';'); o.push_str("icon_kind="); self.icon_kind.show(o); o.push(';'); o.push_str("icon="); self.icon.show(o); o.push(';'); o.push_str("version="); self.version.show(o); o.push(';'); o.push_str("design="); self.design.show(o); o.push(';'); o.push('}') } }
impl Show for game_values::equipment::VariantDesignState<u64> { fn show(&self, o: &mut String) { o.push('{'); o.push_str("parent="); self.parent.show(o); o.push(';'); o.push_str("max_version="); self.max_version.show(o); o.push(';'); o.push_str("is_frame="); self.is_frame.show(o); o.push(';'); o.push_str("manpower="); self.manpower.show(o); o.push(';'); o.push_str("auto_upgraded="); self.auto_upgraded.show(o); o.push(';'); o.push_str("highlight="); self.highlight.show(o); o.push(';'); o.push_str("can_upgrade_type="); self.can_upgrade_type.show(o); o.push(';'); o.push_str("can_upgrade_variant="); self.can_upgrade_variant.show(o); o.push(';'); o.push_str("can_upgrade_modules="); self.can_upgrade_modules.show(o); o.push(';'); o.push_str("role_icon_index="); self.role_icon_index.show(o); o.push(';'); o.push_str("division_names_group="); self.division_names_group.show(o); o.push(';'); o.push_str("pending_parent_version="); self.pending_parent_version.show(o); o.push(';'); o.push_str("module_priority_sum="); self.module_priority_sum.show(o); o.push(';'); o.push_str("module_mission_exclusions="); self.module_mission_exclusions.show(o); o.push(';'); o.push_str("terrain_attrition="); self.terrain_attrition.show(o); o.push(';'); o.push_str("niches="); self.niches.show(o); o.push(';'); o.push_str("build_cost="); self.build_cost.show(o); o.push(';'); o.push_str("build_resources="); self.build_resources.show(o); o.push(';'); o.push_str("design_team="); self.design_team.show(o); o.push(';'); o.push_str("design_team_serialized="); self.design_team_serialized.show(o); o.push(';'); o.push_str("design_team_traits="); self.design_team_traits.show(o); o.push(';'); o.push_str("design_team_bonus="); self.design_team_bonus.show(o); o.push(';'); o.push_str("named_bonuses="); self.named_bonuses.show(o); o.push(';'); o.push_str("bonus_sources="); self.bonus_sources.show(o); o.push(';'); o.push_str("named_sources="); self.named_sources.show(o); o.push(';'); o.push_str("mission_stats="); self.mission_stats.show(o); o.push(';'); o.push_str("stat_cache="); self.stat_cache.show(o); o.push(';'); o.push('}') } }
impl Show for VariantIconChange { fn show(&self, o: &mut String) { o.push('{'); o.push_str("active="); self.active.show(o); o.push(';'); o.push_str("kind="); self.kind.show(o); o.push(';'); o.push_str("text="); self.text.show(o); o.push(';'); o.push('}') } }
impl Show for game_values::equipment::VariantMissionStats { fn show(&self, o: &mut String) { o.push('{'); o.push_str("mask="); self.mask.show(o); o.push(';'); o.push_str("stats="); self.stats.show(o); o.push(';'); o.push('}') } }
impl Show for game_values::equipment::VariantModuleMissionExclusion { fn show(&self, o: &mut String) { o.push('{'); o.push_str("module_token="); self.module_token.show(o); o.push(';'); o.push_str("mask="); self.mask.show(o); o.push(';'); o.push('}') } }
impl Show for VariantModuleRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("variant="); self.variant.show(o); o.push(';'); o.push_str("source_ordinal="); self.source_ordinal.show(o); o.push(';'); o.push_str("slot="); self.slot.show(o); o.push(';'); o.push_str("definition_token="); self.definition_token.show(o); o.push(';'); o.push_str("definition_active="); self.definition_active.show(o); o.push(';'); o.push('}') } }
impl Show for game_values::equipment::VariantNamedBonus { fn show(&self, o: &mut String) { o.push('{'); o.push_str("owner="); self.owner.show(o); o.push(';'); o.push_str("handle="); self.handle.show(o); o.push(';'); o.push_str("name="); self.name.show(o); o.push(';'); o.push_str("description="); self.description.show(o); o.push(';'); o.push('}') } }
impl Show for VariantOrganisationChange { fn show(&self, o: &mut String) { o.push('{'); o.push_str("organisation="); self.organisation.show(o); o.push(';'); o.push_str("live="); self.live.show(o); o.push(';'); o.push('}') } }
impl Show for VariantScalarChange { fn show(&self, o: &mut String) { o.push('{'); o.push_str("obsolete="); self.obsolete.show(o); o.push(';'); o.push_str("auto_upgraded="); self.auto_upgraded.show(o); o.push(';'); o.push_str("highlight="); self.highlight.show(o); o.push(';'); o.push_str("max_version="); self.max_version.show(o); o.push(';'); o.push_str("role_icon_index="); self.role_icon_index.show(o); o.push(';'); o.push_str("display_name="); self.display_name.show(o); o.push(';'); o.push_str("model="); self.model.show(o); o.push(';'); o.push_str("icon="); self.icon.show(o); o.push(';'); o.push_str("names_group="); self.names_group.show(o); o.push(';'); o.push_str("niches="); self.niches.show(o); o.push(';'); o.push('}') } }
impl Show for VariantSnapshot { fn show(&self, o: &mut String) { o.push('{'); o.push_str("definition="); self.definition.show(o); o.push(';'); o.push_str("modules="); self.modules.show(o); o.push(';'); o.push_str("stats="); self.stats.show(o); o.push(';'); o.push_str("upgrades="); self.upgrades.show(o); o.push(';'); o.push('}') } }
impl Show for VariantSnapshotDefinition { fn show(&self, o: &mut String) { o.push('{'); o.push_str("id="); self.id.show(o); o.push(';'); o.push_str("equipment_token="); self.equipment_token.show(o); o.push(';'); o.push_str("creator_link="); self.creator_link.show(o); o.push(';'); o.push_str("origin_link="); self.origin_link.show(o); o.push(';'); o.push_str("append_variant_name="); self.append_variant_name.show(o); o.push(';'); o.push_str("obsolete="); self.obsolete.show(o); o.push(';'); o.push_str("classifier_flags="); self.classifier_flags.show(o); o.push(';'); o.push_str("mission_mask="); self.mission_mask.show(o); o.push(';'); o.push_str("display_name="); self.display_name.show(o); o.push(';'); o.push_str("variant_name="); self.variant_name.show(o); o.push(';'); o.push_str("explicit_entity="); self.explicit_entity.show(o); o.push(';'); o.push_str("archetype_token="); self.archetype_token.show(o); o.push(';'); o.push_str("icon_active="); self.icon_active.show(o); o.push(';'); o.push_str("icon_kind="); self.icon_kind.show(o); o.push(';'); o.push_str("icon="); self.icon.show(o); o.push(';'); o.push_str("version="); self.version.show(o); o.push(';'); o.push_str("design="); self.design.show(o); o.push(';'); o.push('}') } }
impl Show for VariantSnapshotModule { fn show(&self, o: &mut String) { o.push('{'); o.push_str("ordinal="); self.ordinal.show(o); o.push(';'); o.push_str("slot="); self.slot.show(o); o.push(';'); o.push_str("definition_token="); self.definition_token.show(o); o.push(';'); o.push_str("active="); self.active.show(o); o.push(';'); o.push('}') } }
impl Show for VariantSnapshotUpgrade { fn show(&self, o: &mut String) { o.push('{'); o.push_str("ordinal="); self.ordinal.show(o); o.push(';'); o.push_str("definition_token="); self.definition_token.show(o); o.push(';'); o.push_str("level="); self.level.show(o); o.push(';'); o.push('}') } }
impl Show for VariantSourceReferences { fn show(&self, o: &mut String) { o.push('{'); o.push_str("direct="); self.direct.show(o); o.push(';'); o.push_str("named="); self.named.show(o); o.push(';'); o.push('}') } }
impl Show for game_values::equipment::VariantStatEntry { fn show(&self, o: &mut String) { o.push('{'); o.push_str("index="); self.index.show(o); o.push(';'); o.push_str("value="); self.value.show(o); o.push(';'); o.push('}') } }
impl Show for VariantStatsRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("variant="); self.variant.show(o); o.push(';'); o.push_str("values="); self.values.show(o); o.push(';'); o.push_str("organisation="); self.organisation.show(o); o.push(';'); o.push_str("organisation_trait_count="); self.organisation_trait_count.show(o); o.push(';'); o.push_str("organisation_bonuses="); self.organisation_bonuses.show(o); o.push(';'); o.push('}') } }
impl Show for VariantUpgradeRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("variant="); self.variant.show(o); o.push(';'); o.push_str("source_ordinal="); self.source_ordinal.show(o); o.push(';'); o.push_str("definition_token="); self.definition_token.show(o); o.push(';'); o.push_str("level="); self.level.show(o); o.push(';'); o.push('}') } }
impl Show for VerdictEntry { fn show(&self, o: &mut String) { o.push('{'); o.push_str("sequence="); self.sequence.show(o); o.push(';'); o.push_str("verdict="); self.verdict.show(o); o.push(';'); o.push('}') } }
impl Show for VolunteerHostRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("position="); self.position.show(o); o.push(';'); o.push_str("host="); self.host.show(o); o.push(';'); o.push_str("deployed_divisions="); self.deployed_divisions.show(o); o.push(';'); o.push_str("air_capacity_modifier="); self.air_capacity_modifier.show(o); o.push(';'); o.push('}') } }
impl Show for WarCapturedProvinceRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("war_first="); self.war_first.show(o); o.push(';'); o.push_str("war_second="); self.war_second.show(o); o.push(';'); o.push_str("direction="); self.direction.show(o); o.push(';'); o.push_str("province="); self.province.show(o); o.push(';'); o.push_str("credited="); self.credited.show(o); o.push(';'); o.push('}') } }
impl Show for WarCell { fn show(&self, o: &mut String) { o.push('{'); o.push_str("target_slot="); self.target_slot.show(o); o.push(';'); o.push_str("active="); self.active.show(o); o.push(';'); o.push('}') } }
impl Show for WarLendLeaseHistoryRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("target="); self.target.show(o); o.push(';'); o.push_str("industry_sent="); self.industry_sent.show(o); o.push(';'); o.push_str("fuel_sent="); self.fuel_sent.show(o); o.push(';'); o.push_str("industry_received="); self.industry_received.show(o); o.push(';'); o.push_str("fuel_received="); self.fuel_received.show(o); o.push(';'); o.push('}') } }
impl Show for WarNameRuleRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("index="); self.index.show(o); o.push(';'); o.push_str("prefix="); self.prefix.show(o); o.push(';'); o.push_str("viewpoint="); self.viewpoint.show(o); o.push(';'); o.push('}') } }
impl Show for WarOverviewCountryRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("major="); self.major.show(o); o.push(';'); o.push_str("divisions="); self.divisions.show(o); o.push(';'); o.push_str("factories="); self.factories.show(o); o.push(';'); o.push_str("view_subject="); self.view_subject.show(o); o.push(';'); o.push_str("score_available="); self.score_available.show(o); o.push(';'); o.push('}') } }
impl Show for WarOwnedRelationRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("owner="); self.owner.show(o); o.push(';'); o.push_str("ordinal="); self.ordinal.show(o); o.push(';'); o.push_str("first_country="); self.first_country.show(o); o.push(';'); o.push_str("second_country="); self.second_country.show(o); o.push(';'); o.push_str("retired="); self.retired.show(o); o.push(';'); o.push_str("first_goal_count="); self.first_goal_count.show(o); o.push(';'); o.push_str("second_goal_count="); self.second_goal_count.show(o); o.push(';'); o.push('}') } }
impl Show for WarParticipationRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("war_first="); self.war_first.show(o); o.push(';'); o.push_str("war_second="); self.war_second.show(o); o.push(';'); o.push_str("direction="); self.direction.show(o); o.push(';'); o.push_str("first_country="); self.first_country.show(o); o.push(';'); o.push_str("second_country="); self.second_country.show(o); o.push(';'); o.push_str("equipment_damage="); self.equipment_damage.show(o); o.push(';'); o.push_str("province_capture="); self.province_capture.show(o); o.push(';'); o.push_str("air_damage="); self.air_damage.show(o); o.push(';'); o.push_str("strategic_bombing="); self.strategic_bombing.show(o); o.push(';'); o.push_str("sunk_ships="); self.sunk_ships.show(o); o.push(';'); o.push_str("sunk_convoys="); self.sunk_convoys.show(o); o.push(';'); o.push_str("casualties="); self.casualties.show(o); o.push(';'); o.push_str("unknown_casualties="); self.unknown_casualties.show(o); o.push(';'); o.push_str("lend_lease_sent="); self.lend_lease_sent.show(o); o.push(';'); o.push_str("lend_lease_received="); self.lend_lease_received.show(o); o.push(';'); o.push('}') } }
impl Show for WarRelationGoalRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("owner="); self.owner.show(o); o.push(';'); o.push_str("relation_ordinal="); self.relation_ordinal.show(o); o.push(';'); o.push_str("side="); self.side.show(o); o.push(';'); o.push_str("ordinal="); self.ordinal.show(o); o.push(';'); o.push_str("handle="); self.handle.show(o); o.push(';'); o.push_str("resolved="); self.resolved.show(o); o.push(';'); o.push_str("type_token="); self.type_token.show(o); o.push(';'); o.push_str("actor="); self.actor.show(o); o.push(';'); o.push_str("recipient="); self.recipient.show(o); o.push(';'); o.push_str("state_count="); self.state_count.show(o); o.push(';'); o.push_str("first_state="); self.first_state.show(o); o.push(';'); o.push_str("country_count="); self.country_count.show(o); o.push(';'); o.push_str("first_country="); self.first_country.show(o); o.push(';'); o.push('}') } }
impl Show for WarRelationRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("first_country="); self.first_country.show(o); o.push(';'); o.push_str("second_country="); self.second_country.show(o); o.push(';'); o.push_str("start_hour="); self.start_hour.show(o); o.push(';'); o.push_str("end_hour="); self.end_hour.show(o); o.push(';'); o.push_str("cancel="); self.cancel.show(o); o.push(';'); o.push_str("first_casualties="); self.first_casualties.show(o); o.push(';'); o.push_str("second_casualties="); self.second_casualties.show(o); o.push(';'); o.push_str("first_unknown_casualties="); self.first_unknown_casualties.show(o); o.push(';'); o.push_str("second_unknown_casualties="); self.second_unknown_casualties.show(o); o.push(';'); o.push_str("first_was_instigator="); self.first_was_instigator.show(o); o.push(';'); o.push('}') } }
impl Show for WargoalJustificationRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("ordinal="); self.ordinal.show(o); o.push(';'); o.push_str("actor="); self.actor.show(o); o.push(';'); o.push_str("recipient="); self.recipient.show(o); o.push(';'); o.push_str("goal_type="); self.goal_type.show(o); o.push(';'); o.push_str("total_cost_raw="); self.total_cost_raw.show(o); o.push(';'); o.push_str("daily_cost_raw="); self.daily_cost_raw.show(o); o.push(';'); o.push_str("progress_raw="); self.progress_raw.show(o); o.push(';'); o.push_str("start="); self.start.show(o); o.push(';'); o.push_str("end="); self.end.show(o); o.push(';'); o.push_str("pay_upfront="); self.pay_upfront.show(o); o.push(';'); o.push_str("threat_raw="); self.threat_raw.show(o); o.push(';'); o.push('}') } }
impl Show for WargoalTargetRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("country="); self.country.show(o); o.push(';'); o.push_str("kind="); self.kind.show(o); o.push(';'); o.push_str("goal="); self.goal.show(o); o.push(';'); o.push_str("ordinal="); self.ordinal.show(o); o.push(';'); o.push_str("value="); self.value.show(o); o.push(';'); o.push('}') } }
impl Show for WeatherDaylight { fn show(&self, o: &mut String) { o.push('{'); o.push_str("updated="); self.updated.show(o); o.push(';'); o.push_str("held="); self.held.show(o); o.push(';'); o.push_str("held_feather="); self.held_feather.show(o); o.push(';'); o.push('}') } }
impl Show for WeatherDisplay { fn show(&self, o: &mut String) { o.push('{'); o.push_str("width="); self.width.show(o); o.push(';'); o.push_str("height="); self.height.show(o); o.push(';'); o.push_str("refresh_interval="); self.refresh_interval.show(o); o.push(';'); o.push_str("refresh_identity="); self.refresh_identity.show(o); o.push(';'); o.push_str("edges="); self.edges.show(o); o.push(';'); o.push('}') } }
impl Show for WeatherProvinceRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("id="); self.id.show(o); o.push(';'); o.push_str("snow="); self.snow.show(o); o.push(';'); o.push_str("permanent_snow="); self.permanent_snow.show(o); o.push(';'); o.push_str("display_snow="); self.display_snow.show(o); o.push(';'); o.push_str("display_mud="); self.display_mud.show(o); o.push(';'); o.push_str("raw_mud="); self.raw_mud.show(o); o.push(';'); o.push_str("temperature="); self.temperature.show(o); o.push(';'); o.push_str("clock="); self.clock.show(o); o.push(';'); o.push_str("display="); self.display.show(o); o.push(';'); o.push_str("temperature_pass="); self.temperature_pass.show(o); o.push(';'); o.push_str("modifiers="); self.modifiers.show(o); o.push(';'); o.push_str("daylight="); self.daylight.show(o); o.push(';'); o.push_str("static_modifiers="); self.static_modifiers.show(o); o.push(';'); o.push('}') } }
impl Show for WeatherRegionAttackInputs { fn show(&self, o: &mut String) { o.push('{'); o.push_str("sample_hour="); self.sample_hour.show(o); o.push(';'); o.push_str("attack="); self.attack.show(o); o.push(';'); o.push_str("breakthrough="); self.breakthrough.show(o); o.push(';'); o.push('}') } }
impl Show for WeatherRegionRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("id="); self.id.show(o); o.push(';'); o.push_str("max_snow="); self.max_snow.show(o); o.push(';'); o.push_str("light_rain="); self.light_rain.show(o); o.push(';'); o.push_str("heavy_rain="); self.heavy_rain.show(o); o.push(';'); o.push_str("snow="); self.snow.show(o); o.push(';'); o.push_str("blizzard="); self.blizzard.show(o); o.push(';'); o.push_str("sandstorm="); self.sandstorm.show(o); o.push(';'); o.push_str("arctic_water="); self.arctic_water.show(o); o.push(';'); o.push_str("attack="); self.attack.show(o); o.push(';'); o.push_str("combat="); self.combat.show(o); o.push(';'); o.push_str("air_detection="); self.air_detection.show(o); o.push(';'); o.push_str("map_modifiers_known="); self.map_modifiers_known.show(o); o.push(';'); o.push_str("naval_detection="); self.naval_detection.show(o); o.push(';'); o.push_str("air_attack="); self.air_attack.show(o); o.push(';'); o.push_str("air_defence="); self.air_defence.show(o); o.push(';'); o.push_str("air_efficiency="); self.air_efficiency.show(o); o.push(';'); o.push_str("custom_sea="); self.custom_sea.show(o); o.push(';'); o.push('}') } }
impl Show for WindowKind { fn show(&self, o: &mut String) { match self { Self::Normal => o.push_str("Normal"), Self::News => o.push_str("News"), Self::Leader => o.push_str("Leader"), Self::Operative => o.push_str("Operative") } } }
impl Show for WindowVerdict { fn show(&self, o: &mut String) { match self { Self::Requested => o.push_str("Requested"), Self::AiControlled => o.push_str("AiControlled"), Self::HiddenOrAiControlled => o.push_str("HiddenOrAiControlled"), Self::NotViewingCountry => o.push_str("NotViewingCountry"), Self::SenderExcluded => o.push_str("SenderExcluded"), Self::PlayerRestrictedNotMajor => o.push_str("PlayerRestrictedNotMajor"), Self::PlayerRestrictedOptionTrigger => o.push_str("PlayerRestrictedOptionTrigger"), Self::ExistingInstance => o.push_str("ExistingInstance"), Self::AlreadyOpen => o.push_str("AlreadyOpen") } } }
impl Show for WingCumulativeRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("id="); self.id.show(o); o.push(';'); o.push_str("accidents="); self.accidents.show(o); o.push(';'); o.push_str("experience="); self.experience.show(o); o.push(';'); o.push('}') } }
impl Show for WingEquipmentRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("wing="); self.wing.show(o); o.push(';'); o.push_str("ordinal="); self.ordinal.show(o); o.push(';'); o.push_str("variant="); self.variant.show(o); o.push(';'); o.push_str("amount_raw="); self.amount_raw.show(o); o.push(';'); o.push('}') } }
impl Show for WorldTensionRow { fn show(&self, o: &mut String) { o.push('{'); o.push_str("total_raw="); self.total_raw.show(o); o.push(';'); o.push_str("source_count="); self.source_count.show(o); o.push(';'); o.push_str("country_aggregate_count="); self.country_aggregate_count.show(o); o.push(';'); o.push('}') } }
impl Show for ZeroSubjectInputs { fn show(&self, o: &mut String) { o.push('{'); o.push_str("relation_type="); self.relation_type.show(o); o.push(';'); o.push_str("parties="); self.parties.show(o); o.push(';'); o.push('}') } }

struct Facts { text: String, count: u64 }
impl Facts {
    fn say<T: Show>(&mut self, what: &str, x: T) { self.text.push_str(what); self.text.push('='); x.show(&mut self.text); self.text.push('\n'); self.count += 1; }
}
fn told<T, E: ToString>(x: Result<T, E>) -> Result<T, String> { x.map_err(|e| e.to_string()) }
impl Show for &str { fn show(&self, o: &mut String) { show_all(self.as_bytes(), o) } }
impl Show for i128 { fn show(&self, o: &mut String) { write!(o, "{self}").unwrap() } }
impl<A: Show, B: Show> Show for (A, B) { fn show(&self, o: &mut String) { self.0.show(o); o.push('/'); self.1.show(o) } }
const HOURS: [i32; 6] = [i32::MIN, -1, 0, 43_808_760, 60_759_361, i32::MAX];
const AMOUNTS: [i64; 11] = [i64::MIN, i64::MIN + 1, -123_456_789, -1, 0, 1, 49_999, 50_000, 100_000, 9_876_543_210, i64::MAX];

impl Out {
    fn drawn<R: RowCodec + Fields + Rnd + Fix + Show>(&mut self, name: &str, n: usize, tweak: impl Fn(&mut R, &mut Random)) -> Vec<R> {
        let mut rows: BTreeMap<u128, (R, u64)> = BTreeMap::new();
        for old in [false, true] {
            for _ in 0..n * 6 {
                if rows.len() >= if old { 2 * n } else { n } { break }
                let mut row: R = self.row(name);
                tweak(&mut row, &mut self.r);
                let mut one = [row];
                round_rows_to_display(&mut one);
                if one[0].check_key_fields().and_then(|_| check_native_key(one[0].key(), R::KEY_BITS)).and_then(|_| encode_typed(&one, &mut Vec::new())).is_err() { continue }
                let [row] = one;
                if old && rows.contains_key(&row.key()) { continue }
                let lacking = if old || (R::KEY_BITS == 0 && self.r.one_in(2)) { missing(&row, &mut self.r, false) } else { 0 };
                if old && lacking == 0 { continue }
                rows.insert(row.key(), (row, lacking));
            }
        }
        let (rows, lacking): (Vec<R>, Vec<u64>) = rows.into_values().unzip();
        let (mut bytes, mut file) = (Vec::new(), Vec::new());
        encode_typed(&rows, &mut bytes).unwrap();
        file.extend_from_slice(&(rows.len() as u32).to_le_bytes());
        block(&mut file, &bytes);
        for lacking in &lacking { file.extend_from_slice(&lacking.to_le_bytes()) }
        fs::write(self.folder.join(format!("{name}.drawn")), file).unwrap();
        rows.into_iter().zip(lacking).map(|(row, lacking)| if lacking == 0 { row } else { without(&row, lacking).unwrap() }).collect()
    }
}

fn facts(out: &mut Out) {
    let mut f = Facts { text: String::new(), count: 0 };
    facts_air(out, &mut f);
    facts_economy(out, &mut f);
    facts_events(out, &mut f);
    facts_land(out, &mut f);
    facts_naval(out, &mut f);
    facts_politics(out, &mut f);
    facts_presentation(out, &mut f);
    facts_projects(out, &mut f);
    facts_wars(out, &mut f);
    facts_weather(out, &mut f);
    facts_intelligence(out, &mut f);
    println!("{} facts", f.count);
    fs::write(out.folder.join("facts.text"), f.text).unwrap();
}

fn facts_air(out: &mut Out, f: &mut Facts) {
    for row in out.drawn::<AirGroundCrewRow>("AirGroundCrews", 80, |row, r| {
        if r.one_in(3) { row.supply_severity = Recorded::Value(None); row.supply_needed = Recorded::Value(None); row.supply_supplied = Recorded::Value(None); row.supply_deficit_extra = Recorded::Value(None) }
    }) {
        f.say("supply_summary", row.supply_summary());
        let mut other = AirGroundCrewRow::without_supply(row.country, row.region, row.enabled);
        f.say("without_supply", other.clone());
        if let Recorded::Value(summary) = row.supply_summary() { other.set_supply(summary); f.say("set_supply", other) }
    }
    for row in out.drawn::<AirNavalPatrolHistoryRow>("AirNavalPatrolHistories", 80, |row, r| {
        if r.one_in(4) { row.index = u32::MAX }
        if r.one_in(5) { row.region = u32::MAX }
        if r.one_in(3) { row.enemy_ships_sunk_raw = 0; row.our_fighters_lost_raw = 0; row.menu = Recorded::Value(None); if r.one_in(2) { row.scenario_channels = Recorded::Value(Some([0; 7])) } }
    }) {
        f.say("is_availability_witness", row.is_availability_witness());
        f.say("is_window", row.is_window());
        f.say("is_menu", row.is_menu());
        f.say("has_values", row.has_values());
        f.say("channels", told(row.channels()));
        if let Ok(channels) = row.channels() { let mut other = AirNavalPatrolHistoryRow::availability_witness(row.country); other.set_channels(&channels); f.say("set_channels", other) }
        if let Some(window) = row.window { f.say("window_marker", AirNavalPatrolHistoryRow::window_marker(row.country, row.region, row.level, window, row.index % 2 == 0)) }
    }
    for row in out.drawn::<AirWingRow>("AirWings", 120, |row, r| {
        row.map_flags = Recorded::Value(Some(small(r, 64).into()));
        row.fuel_context_mode = Recorded::Value(if r.one_in(5) { None } else { Some(r.next() as u32 % 300) });
        row.fuel_override_resolved = Recorded::Value(Some(small(r, 3).into()));
    }) {
        f.say("training_stop", row.training_stop());
        f.say("attachment_coverage", row.attachment_coverage());
        f.say("assigned_to_raid", row.assigned_to_raid());
        match row.fuel_inputs() {
            Ok(x) => { f.say("base_fuel", x.base_fuel); f.say("current_type", x.current_type); f.say("effective_aircraft", x.effective_aircraft); f.say("context_mode", x.context_mode); f.say("capacity_class", x.capacity_class); f.say("override_resolved", x.override_resolved) }
            Err(why) => f.say("fuel_inputs", why),
        }
    }
    for cause in 0..8 { f.say("bombing cause", BuildingBombingDamageCause::try_from(cause).unwrap().as_str()) }
}

fn facts_economy(out: &mut Out, f: &mut Facts) {
    for row in out.drawn::<CombatLogObserverRow>("CombatLogObservers", 200, |row, r| {
        row.kind = small(r, 30);
        if r.one_in(3) { row.index = u64::MAX }
    }) {
        let (kind, item, words) = row.fact();
        f.say("fact", (kind, (item, words)));
        let key = row.semantic_key();
        f.say("semantic_key", (key.0, (key.1, (key.2, (key.3, key.4)))));
        let order = row.logical_order();
        f.say("logical_order", (order.0, (order.1, (order.2, order.3))));
        f.say("from_fact", told(CombatLogObserverRow::from_fact(row.combat, row.attacker, row.kind, row.item, words)));
        f.say("from_fact whole", told(CombatLogObserverRow::from_fact(row.combat, row.attacker, row.kind, row.item, [1, 2, 3, 0, 0])));
    }
    for flags in 0..64 { f.say("domain", EquipmentDomain::of(flags << 1 | flags >> 5).flags()) }
    for row in out.drawn::<CountryFuelRow>("CountryFuel", 60, |row, r| {
        if let Recorded::Value(day) = &mut row.award_day {
            day.last_hour = if r.one_in(2) { FuelAwardDayHour::Host } else { FuelAwardDayHour::Stamped(60_759_361 - i32::from(small(r, 5))) };
            let end = day.last_hour.at(60_759_361);
            let n = 1 + r.next() % 9;
            day.recipients = many(r, n);
            for x in &mut day.recipients {
                let (first, last) = (small(r, 24), small(r, 24));
                x.kind = small(r, 3).into();
                x.reference = small(r, 3).into();
                x.first_hour = end - i32::from(first.max(last));
                x.last_hour = end - i32::from(first.min(last));
            }
            if r.one_in(3) {
                let at = r.next() as usize % day.recipients.len();
                let x = &mut day.recipients[at];
                match r.next() % 5 { 0 => x.kind = 3 + r.next() as u32 % 400, 1 => x.first_hour = end - 24, 2 => { x.first_hour = end + 1; x.last_hour = end + 1 } 3 => { x.first_hour = end - 3; x.last_hour = end - 4 } _ => x.first_hour = i32::MIN }
            }
        }
    }) {
        for parts in [Ok(&[][..]), Err("nobody read them")] {
            let mut again = [row.clone()];
            assemble_demand_parts(&mut again, parts);
            f.say("demand missing", again[0].demand.clone());
        }
        if let Recorded::Value(day) = row.award_day {
            for hour in HOURS { f.say("award hour", day.last_hour.at(hour)); f.say("award splittable", day.splittable(hour)) }
            let hour = day.last_hour.at(60_759_361);
            match day.split(row.country, hour) {
                Ok((day, rows)) => { f.say("award day", day); f.say("award recipients", rows) }
                Err(why) => f.say("award split", why.to_string()),
            }
        }
        if let Recorded::Value(read) = row.demand {
            f.say("demand splittable", read.splittable());
            match read.split(row.country) {
                Ok((read, parts)) => {
                    f.say("demand read", read.clone());
                    f.say("demand parts", parts.clone());
                    for parts in [Ok(&parts[..]), Ok(&parts[..parts.len() / 2]), Err("nobody read them")] {
                        let mut again = [CountryFuelRow { country: row.country, demand: Recorded::Value(read.clone()), ..Default::default() }];
                        assemble_demand_parts(&mut again, parts);
                        f.say("demand assembled", again[0].demand.clone());
                    }
                }
                Err(why) => f.say("demand split", why.to_string()),
            }
        }
    }
    for n in [65_536, 65_537] {
        let read = FuelDemandRead { contexts: vec![Default::default(); n], ..Default::default() };
        f.say("demand full", (read.splittable(), told(read.split(1).map(|x| x.1.len() as u64))));
        let day = FuelAwardDay { recipients: vec![FuelAwardDayRecipient { first_hour: 5, last_hour: 5, ..Default::default() }; n], ..Default::default() };
        f.say("award full", (day.splittable(5), told(day.split(1, 5).map(|x| x.1.len() as u64))));
    }
    for row in out.drawn::<VariantChangeRow>("VariantChanges", 120, |_, _| {}) {
        if let Some(change) = &row.scalar { f.say("changes_design", change.changes_design()) }
        if let Some(snapshot) = &row.snapshot {
            let mut definition = snapshot.try_definition().unwrap();
            f.say("definition_row", definition.clone());
            f.say("matches", snapshot.definition.matches(&definition));
            for at in 0..17 {
                definition = snapshot.try_definition().unwrap();
                match at {
                    0 => definition.id ^= 1, 1 => definition.equipment_token ^= 1, 2 => definition.creator_link ^= 1, 3 => definition.origin_link ^= 1, 4 => definition.append_variant_name ^= 1, 5 => definition.obsolete ^= 1,
                    6 => definition.classifier_flags ^= 1, 7 => definition.mission_mask ^= 1, 8 => definition.display_name.push(7), 9 => definition.variant_name.push(7), 10 => definition.explicit_entity.push(7), 11 => definition.archetype_token ^= 1,
                    12 => definition.icon_active ^= 1, 13 => definition.icon_kind ^= 1, 14 => definition.icon.push(7), 15 => definition.version = Recorded::NotRecorded, _ => definition.design = Recorded::NotRecorded,
                }
                f.say("matches another", (at, snapshot.definition.matches(&definition)));
            }
        }
    }
    let definitions = out.drawn::<VariantDefinitionRow>("VariantDefinitions", 40, |_, _| {});
    let changes = out.drawn::<VariantChangeRow>("VariantScalarChanges", 80, |row, r| {
        let mut change = VariantScalarChange { obsolete: Some(1), ..Rnd::rnd(r) };
        if !r.one_in(4) { change.auto_upgraded = None }
        if !r.one_in(4) { change.highlight = None }
        if !r.one_in(4) { change.max_version = None }
        if !r.one_in(4) { change.role_icon_index = None }
        if !r.one_in(4) { change.names_group = None }
        if !r.one_in(4) { change.niches = None }
        *row = VariantChangeRow { sequence: 1 + r.next() % 1_000_000, hour: 5, variant: 7, scalar: Some(change), ..Default::default() }
    });
    for row in &changes { if let Some(change) = &row.scalar { f.say("changes_design", change.changes_design()) } }
    for (row, change) in definitions.iter().zip(&changes) {
        let mut row = row.clone();
        if let Some(change) = &change.scalar { f.say("apply_definition", told(change.apply_definition(&mut row))); f.say("applied", row) }
    }
    for row in out.drawn::<VariantBonusSnapshotRow>("VariantBonusSnapshots", 60, |_, _| {}) {
        let mut source = row.source.clone();
        if let Recorded::Value(name) = &row.trait_name { source.trait_name = name.clone() }
        f.say("bonus id", variant_bonus_snapshot_id(&source));
        f.say("holds", row.holds(&source));
        f.say("holds another", row.holds(&row.source));
        f.say("snapshot row", VariantBonusSnapshotRow::new(9, source));
    }
    for row in out.drawn::<DivisionEquipmentDeletionRow>("DivisionEquipmentDeletions", 40, |_, _| {}) {
        f.say("disposition", row.disposition.as_str());
        f.say("is_temporary_transfer", row.disposition.is_temporary_transfer());
        f.say("event_name", row.event_name());
    }
    for fate in FATES { f.say("fate", (fate.as_str(), fate.is_temporary_transfer())) }
    for cause in 0..27 { f.say("cause name", EquipmentDestructionCause::try_from(cause).unwrap().as_str()) }
    for row in out.drawn::<ProductionLineConversionRow>("ProductionLineConversions", 60, |row, r| { row.state = small(r, 4); if row.state != 0 { row.source = 0 } }) { f.say("conversion source", told(row.source())) }
    for row in out.drawn::<ProductionLineOutputRow>("ProductionLineOutput", 60, |_, _| {}) { f.say("output purpose", row.purpose() as u8) }
    for row in out.drawn::<VariantStatsRow>("VariantStats", 30, |_, _| {}) { for lane in 0..12 { f.say("stat", told(row.stat(lane))) } }
    f.say("cache stats", VariantStatsRow::cache_stats_for(79).collect::<Vec<_>>());
    for row in out.drawn::<MarketEventRow>("MarketEvents", 60, |row, r| { row.kind = 34; row.ordinal = small(r, 8).into() }) { f.say("delivery", row.delivery_unavailable_reason()) }
    for row in out.drawn::<CountryProductionModifiersRow>("CountryProductionModifiers", 60, |row, r| {
        for tree in &mut row.trees { if tree.failure.is_empty() { tree.nodes[0].value = (r.next() % 400_000) as i64 - 200_000 } else if !r.one_in(4) { tree.failure.clear(); tree.nodes = Rnd::rnd(r); tree.nodes[0].value = (r.next() % 90_000) as i64 } }
        row.power_raw = (r.next() % 150_000) as i64;
        row.factory_speed = [500_000, 400_000, 300_000, -200_000];
    }) {
        f.say("factory", row.factory_output(false));
        f.say("dockyard", row.factory_output(true));
        for tree in &row.trees { f.say("modifier", row.modifier(tree.key)) }
    }
}

fn facts_events(out: &mut Out, f: &mut Facts) {
    for code in 0..=255u8 {
        let route = told(EventFeedRoute::decode(&mut Decoder::new(&[code])));
        if let Ok(route) = route { f.say("route", format!("{route:?}")) } else { f.say("route", route.is_ok()) }
    }
    let feeds: Vec<EventFeedHistoryRow> = (0..16).flat_map(|at| out.drawn::<EventFeedHistoryRow>(&format!("EventFeedHistory{at}"), 1, |_, _| {})).collect();
    let mut file = Vec::new();
    for row in &feeds {
        for (mask, by) in [(2, -4_000), (2, -1), (2, 1), (2, 24), (2, 100_000), (1, 1)] {
            let mut values = Vec::new();
            if mask == 2 { encode_native_change(&row.read_hour.wrapping_add(by), Some(&row.read_hour), None, &mut values) } else { encode_native_change(&row.generation.wrapping_add(1), Some(&row.generation), None, &mut values) }.unwrap();
            let delta = DeltaRow { format: replay_data::kit::FORMAT_VERSION, key: 0, mask, values: values.clone(), recorded_fields: 11 };
            f.say("feed later", told(EventFeedHistoryRow::apply_delta(&delta, Some(row.clone()))));
            block(&mut file, &[&1u32.to_le_bytes()[..], &[0, mask as u8, 0], &values, &0u32.to_le_bytes()].concat());
        }
    }
    fs::write(out.folder.join("Feed.later"), &file).unwrap();
    for mut row in feeds {
        row.intern_tokens().unwrap();
        f.say("interned", row.clone());
        for refusals in 0..32 {
            row.script_refusals = refusals;
            f.say("refused families", row.refused_script_families().map(str::to_string).collect::<Vec<_>>());
            for (family, _) in SCRIPT_FAMILY_NAMES { f.say("family coverage", row.script_family_coverage(family)) }
        }
    }
    f.say("identity", EventFeedEventIdentity { kind: 7, id: 4_000_000_000 }.to_string());
    for name in ["None", "Coup", "coup", "AnnexEffect", ""] { f.say("named", EventFeedRoute::named(name)) }
    for bits in 0..300 { f.say("faults", told(MapEventFaults::from_bits(bits).map(|x| x.iter().map(|x| x.name().to_string()).collect::<Vec<_>>()))) }
    for index in 0..12 { f.say("map family", told(MapEventFamily::from_index(index).map(|x| x.name().to_string()))); f.say("building reason", MapEventBuildingReason::from_native(index.into())) }
    let rows: Vec<MapEventsRow> = (0..20).flat_map(|at| out.drawn::<MapEventsRow>(&format!("MapEvents{at}"), 1, |row, r| { row.epoch = small(r, 2).into(); })).collect();
    for (i, row) in rows.iter().enumerate() {
        for index in 0..8 { f.say("health", row.health(MapEventFamily::from_index(index).unwrap())) }
        for event in &row.events { f.say("family", event.payload.family().name()) }
        if i != 0 { f.say("continues", row.continues(&rows[i - 1])) }
        let mut next = row.clone();
        next.from_hour = row.to_hour;
        next.first_sequence = row.next_sequence;
        f.say("continues next", next.continues(row));
        for at in 0..3 {
            let mut other = next.clone();
            match at { 0 => other.epoch ^= 1, 1 => other.first_sequence ^= 1, _ => other.from_hour ^= 1 }
            f.say("continues another", other.continues(row));
        }
    }
    for row in out.drawn::<NuclearStrikeRow>("NuclearStrikes", 60, |_, _| {}) { for part in [NuclearStrikePart::WarSupport, NuclearStrikePart::Buildings, NuclearStrikePart::Units, NuclearStrikePart::Equipment] { f.say("nuclear part", row.complete(part)) } }
}

fn facts_land(out: &mut Out, f: &mut Facts) {
    for row in out.drawn::<LandCombatDetailsRow>("LandCombatDetails", 40, |_, _| {}) {
        for side in 0..2 { match row.cas_inputs(side) { Some((a, b)) => f.say("cas", (a, b)), None => f.say("cas", false) } }
    }
    let id = |x: &mut u64, r: &mut Random| *x = 1 + r.next() % 90;
    let panels = out.drawn::<DivisionPanelStatsRow>("DivisionPanelStats", 40, |row, r| id(&mut row.division, r));
    let statuses = out.drawn::<DivisionStatusRow>("DivisionStatus", 40, |row, r| {
        id(&mut row.division, r);
        if r.one_in(2) { row.supply_ratio = row.supply_ratio.map(|x| x.wrapping_abs() % 100_001) }
    });
    let movements = out.drawn::<DivisionMovementRow>("DivisionMovement", 40, |row, r| id(&mut row.division, r));
    let members = out.drawn::<LandCombatDivisionRow>("LandCombatDivisions", 80, |row, r| { id(&mut row.division, r); row.combat = small(r, 6).into(); row.side = small(r, 2); row.ordinal = small(r, 6).into(); if !r.one_in(4) { row.own = None } });
    for x in land_combat_member_values(&members, &panels, &statuses, &movements) { f.say("member values", x) }
    for row in out.drawn::<LandCombatDivisionModifierRow>("LandCombatDivisionModifiers", 60, |row, r| { row.combat = small(r, 6).into(); row.side = small(r, 2); row.ordinal = small(r, 6).into(); if !r.one_in(4) { row.division = None } }) { f.say("division_in", row.division_in(&members)) }
    for row in out.drawn::<LandCombatEdgesRow>("LandCombatEdges", 80, |_, _| {}) { f.say("withheld", row.withheld_reason()) }
    for row in out.drawn::<SupplyNodeRow>("SupplyNodes", 30, |_, _| {}) { f.say("is_vertex", row.is_vertex()) }
    for row in out.drawn::<TrainInventoryRow>("TrainInventories", 30, |_, _| {}) { for at in 0..700 { if row.controller_access.get(at) != Some(0) { f.say("access", (at, row.controller_access.get(at))) } } }
    for (row, panel) in movements.iter().zip(&panels) { f.say("base_speed", row.base_speed(Some(panel))); f.say("base_speed alone", row.base_speed(None)) }
    for row in &panels {
        f.say("maximum_hit_points", row.maximum_hit_points());
        f.say("maximum_organisation", row.maximum_organisation());
        for selector in 0..40 { f.say("word", row.word(selector)) }
    }
    for row in &statuses {
        f.say("officer", row.officer_experience());
        f.say("casualties_taken", row.casualties_taken());
        f.say("panel_source", row.panel_source());
        for manpower in [i32::MIN, -5, 0, 1, 7_000, i32::MAX] { f.say("normalized_experience", row.normalized_experience(manpower)) }
        f.say("supply_exact", row.supply_exact());
        f.say("displayed_supply_ratio", row.displayed_supply_ratio());
        f.say("ratio bounds", row.recorded_supply_ratio_bounds());
        for hours in [-1, 0, 1, 72, i32::MAX] { f.say("grace", row.displayed_supply_grace(Some(hours))); f.say("grace bounds", row.recorded_supply_grace_bounds(hours)) }
        f.say("no grace", row.displayed_supply_grace(None));
        f.say("has_attrition", row.has_attrition());
    }
    for a in AMOUNTS {
        f.say("maximum", DivisionPanelStatsRow::maximum(Some(a)));
        f.say("shown_maximum", DivisionPanelStatsRow::shown_maximum(None, Some(a)));
        for b in AMOUNTS {
            f.say("shown both", DivisionPanelStatsRow::shown_maximum(Some(a), Some(b)));
            f.say("displayed_supply", DivisionStatusRow::displayed_supply(Some(a), Some(b)));
            f.say("ratio_bounds", DivisionStatusRow::supply_ratio_bounds(Some(a), Some(b)));
            f.say("displayed_attrition", DivisionStatusRow::displayed_attrition(a, b));
            f.say("attrition", DivisionStatusRow::attrition(a, b));
            for hours in [-3, 0, 1, 72, i32::MAX] {
                f.say("grace_bounds", DivisionStatusRow::supply_grace_bounds(a, Some(b), hours));
                f.say("effective", DivisionStatusRow::effective_supply_bounds([a, a], b, [b, b], hours));
                f.say("effective wide", DivisionStatusRow::effective_supply_bounds([a.min(b), a.max(b)], a, [a.min(b), a.max(b)], hours));
            }
        }
        f.say("ratio alone", DivisionStatusRow::supply_ratio_bounds(Some(a), None));
        for hours in [-3, 0, 1, 72, i32::MAX] { f.say("displayed_grace", DivisionStatusRow::displayed_grace(a, Some(hours))); f.say("grace_bounds alone", DivisionStatusRow::supply_grace_bounds(a, None, hours)) }
    }
    f.say("loss_sum", LandCombatSideDetails::loss_sum(&std::array::from_fn(|i| AMOUNTS[i % 11])));
}

fn facts_naval(out: &mut Out, f: &mut Facts) {
    let lines = out.drawn::<NavalRefitProgressRow>("NavalRefitProgress", 20, |row, r| row.line = small(r, 40).into());
    for row in out.drawn::<NavalRefitShipRow>("NavalRefitShips", 60, |row, r| row.line = small(r, 45).into()) { f.say("resolve_line", row.resolve_line(&lines).map(|x| x.line)) }
    use engine_reference_values::modifier_keys as keys;
    let asked = [keys::NAVAL_COORDINATION, keys::NAVAL_DETECTION, keys::NAVAL_SPEED_FACTOR, keys::SPOTTING_CHANCE, keys::NIGHT_SPOTTING_CHANCE, keys::NAVY_VISIBILITY, keys::CONVOY_RAIDING_EFFICIENCY_FACTOR, keys::NAVAL_RANGE, keys::NAVAL_RANGE_FACTOR];
    for row in out.drawn::<NavalMissionTaskForceRow>("NavalMissionTaskForces", 40, |_, _| {}) { for key in asked { f.say("force value", (key, row.value(key))) } }
    for row in out.drawn::<NavalMissionCountryRow>("NavalMissionCountries", 40, |_, _| {}) { for key in asked.into_iter().chain([keys::CONVOY_ESCORT_EFFICIENCY, keys::NAVY_WEATHER_PENALTY, keys::UNDERWAY_REPLENISHMENT_RANGE_FACTOR]) { f.say("country value", told(row.value(key))) } }
    for row in out.drawn::<NavalMissionCommanderRow>("NavalMissionCommanders", 40, |_, _| {}) { for key in asked { f.say("commander value", told(row.value(key))) } }
}

fn facts_politics(out: &mut Out, f: &mut Facts) {
    for row in out.drawn::<CountryPowerChangeRow>("CountryPowerChanges", 100, |_, _| {}) { f.say("balance_after", row.balance_after()); f.say("realized_delta", row.realized_delta_raw()) }
    for bit in 0..11 { f.say("kind_name", GlobalSavedEventTargetRow::kind_name(1 << bit)) }
    for row in out.drawn::<StateCoreRow>("StateCores", 40, |_, _| {}) { f.say("state_locations", row.state_locations().map(|x| x.collect::<Vec<_>>())); f.say("province_locations", row.province_locations().map(|x| x.collect::<Vec<_>>())) }
    for row in out.drawn::<CountryStabilityInputRow>("CountryStabilityInputs", 30, |_, _| {}) { f.say("totals", row.totals()) }
}

fn facts_presentation(out: &mut Out, f: &mut Facts) {
    for row in out.drawn::<CountryAppearanceRow>("CountryAppearances", 60, |row, r| { let mut shade = || ((r.next() % 1_700) as f32 / 1_000.0 - 0.3).to_bits(); (row.red, row.green, row.blue) = (shade(), shade(), shade()) }) { f.say("map_color", row.map_color()) }
    for row in (0..12).flat_map(|at| out.drawn::<LocalPlayerRow>(&format!("LocalPlayer{at}"), 1, |row, _| { row.country = [7, 0, u32::MAX, 1 << 31][at % 4]; row.observer_country = [5, 0, u32::MAX][at / 4] })).collect::<Vec<_>>() { f.say("viewing_country", row.viewing_country()) }
    for row in out.drawn::<CharacterPortraitRow>("CharacterPortraits", 80, |row, r| {
        row.portraits = many(r, 5);
        for x in &mut row.portraits { x.size = small(r, 3).into(); x.category = small(r, 3).into() }
        row.portraits.sort_by_key(|x| (x.size, x.category));
    }) {
        for size in 0..4 { for category in 0..4 { f.say("portrait_entry", portrait_entry(&row.portraits, category, size).map(|x| row.portraits.iter().position(|y| std::ptr::eq(x, y)).unwrap())) } }
    }
    let mut templates = out.drawn::<DivisionTemplateRow>("DivisionTemplates", 30, |row, r| { row.template = small(r, 80).into(); if r.one_in(2) { row.name.clear() } });
    for row in out.drawn::<DivisionTemplateIconRow>("DivisionTemplateIcons", 60, |row, r| { row.template = r.next() % 160 }) {
        for hour in HOURS {
            let daily = templates.iter().find(|x| x.template == row.template);
            match row.display_name_inputs(hour, daily) { Ok(x) => f.say("display_name", (x.literal.to_vec(), x.fallback_key.map(|x| x.to_vec()))), Err(why) => f.say("display_name", why) }
        }
    }
    templates.clear();
    for row in out.drawn::<CountryCounterInputRow>("CountryCounterInputs", 60, |row, r| {
        row.air_combat_modifiers_known = Recorded::Value(!r.one_in(4));
        if r.one_in(2) { row.directed_wars = Recorded::Value(Some(DirectedWars { sample_hour: PacketHour::Host, receiver_raw_id: 3, receiver_slot: 3, matrix_count: 8, complete_active_domain: r.one_in(2),
            cells: vec![WarCell { target_slot: 1, active: true }, WarCell { target_slot: 4, active: false }], refused_slots: if r.one_in(3) { vec![4] } else { vec![5] } })) }
    }) {
        for key in 0..900 { f.say("air_combat_modifier", told(row.air_combat_modifier(key))) }
        if let Recorded::Value(Some(wars)) = &row.directed_wars {
            for (hour, id, slot) in [(5, 3, 3), (5, wars.receiver_raw_id, wars.receiver_slot), (5, 4, 3)] {
                f.say("admit", told(wars.admit(hour, id, slot).map(|_| true)));
            }
            if let Ok(context) = wars.admit(5, wars.receiver_raw_id, wars.receiver_slot) { for slot in 0..10 { f.say("pointer_active", told(context.pointer_active(slot))) } }
        }
    }
}

fn facts_projects(out: &mut Out, f: &mut Facts) {
    for a in AMOUNTS { f.say("nuke", NukeRow::shown(a)) }
    for row in out.drawn::<RaidRow>("Raids", 60, |row, r| row.completion_recorded = small(r, 4)) { f.say("end_hour", row.end_hour_recorded()); f.say("completion_country", row.completion_country_recorded()) }
    for row in out.drawn::<AceRangeInputRow>("AceRangeInputs", 60, |_, _| {}) { f.say("attack positive", told(row.type_attack_positive())); f.say("defence positive", told(row.type_defence_positive())); f.say("speed modifier", told(row.type_speed_modifier())) }
    for row in out.drawn::<RaidTargetRow>("RaidTargets", 200, |row, r| {
        let s = &mut row.scope;
        if r.one_in(2) { s.building_type = 0 }
        if r.one_in(2) { s.province = 0 }
        if r.one_in(2) { s.state = 0 }
        if r.one_in(2) { s.leader_province = 0 }
        if r.one_in(2) { s.building_country = 0 }
    }) {
        let answer = |x: u32| if x % 7 == 6 { Err(format!("nobody knows {x}")) } else { Ok(x % 5) };
        f.say("country_with", row.scope.country_with(answer, |x| answer(x ^ 1)));
        f.say("state_with", row.scope.state_with(answer));
    }
}

fn facts_wars(out: &mut Out, f: &mut Facts) {
    for row in out.drawn::<DoctrineMasteryGrantRow>("DoctrineMasteryGrants", 60, |_, _| {}) { for at in [0, 5, u64::MAX, row.expiry_events_at_anchor.wrapping_add(3)] { f.say("days_at", row.days_at(at)) } }
    for a in AMOUNTS { for b in AMOUNTS { f.say("normalized", FactionAccountRow::normalized(a, b)) } }
    let accounts = out.drawn::<FactionAccountRow>("FactionAccounts", 260, |row, r| {
        row.account = if r.one_in(4) { 0 } else { small(r, 6).into() };
        row.kind = small(r, 5).into();
        row.ordinal = if row.kind == 0 { 0 } else { small(r, 7).into() };
        row.rank_faction = small(r, 2).into();
        row.rank_derived = small(r, 2);
        row.rank_members = small(r, 5).into();
        row.influence_faction = small(r, 2).into();
        row.influence_supplied = u8::from(!r.one_in(5));
        row.projection_derived = small(r, 16);
        row.influence_refresh = small(r, 2).into();
        row.projection_refresh = small(r, 2).into();
        if r.one_in(2) { row.rank_input_raw = small(r, 3).into() }
        if r.one_in(3) { row.initiative_steps = small(r, 9).into(); row.initiative_product_raw = (r.next() >> 20) as i64 }
        if r.one_in(3) { row.initiative_product_raw = (r.next() >> 2) as i64 }
    });
    for row in &accounts {
        f.say("initiative", row.initiative());
        f.say("influence_share", row.influence_share());
        f.say("projection_share", row.projection_share());
        f.say("projection", told(row.projection(&accounts)));
        f.say("rank", told(row.rank(&accounts)));
        f.say("statistics", FactionAccountRow::statistics(&accounts, row.account, row.kind).collect::<Vec<_>>());
    }
    for faction in 0..20 {
        let members = 2 + faction % 5;
        let rows = out.drawn::<FactionAccountRow>(&format!("FactionRanks{faction}"), members as usize, |row, r| {
            (row.account, row.kind, row.ordinal) = ((r.next() % 1_000_000) as u32, 0, 0);
            (row.rank_faction, row.rank_derived, row.rank_members) = (7, 1, members);
            (row.rank_input_raw, row.rank_input_order) = (small(r, 2).into(), small(r, 9).into());
        });
        for row in &rows { f.say("rank in a faction", told(row.rank(&rows))) }
    }
    for row in out.drawn::<FactionProjectionRow>("FactionProjections", 80, |row, r| {
        row.faction = r.next() % 60;
        if r.one_in(2) { row.faction %= 2 }
        row.influence_phase = small(r, 3).into();
        row.influence_accounts = many::<u8>(r, 2).into_iter().map(|x| u32::from(x % 6)).collect();
        row.influence_members = 2 + u32::from(r.one_in(6));
    }) { f.say("influence_total", told(row.influence_total(&accounts))) }
    for row in out.drawn::<WargoalJustificationRow>("WargoalJustifications", 80, |row, r| {
        if r.one_in(3) { row.end = 43_791_240 + small(r, 2) as i32 } else if r.one_in(2) { row.end = 919_791_263 + small(r, 3) as i32 }
        if r.one_in(2) { row.total_cost_raw = (r.next() % 90_000_000) as i64; row.progress_raw = (r.next() % 90_000_000) as i64; row.daily_cost_raw = (r.next() % 300_000) as i64 }
    }) { f.say("dated_end", row.dated_end()); for hour in HOURS { f.say("completion_hour", row.completion_hour(hour)) } }
    for row in out.drawn::<CountryWargoalRow>("CountryWargoals", 60, |row, r| if r.one_in(2) { row.expires = 43_817_518 + small(r, 4) as i32 }) { f.say("serialized_expiry", row.serialized_expiry()) }
    for row in out.drawn::<WarParticipationRow>("WarParticipation", 60, |_, _| {}) { f.say("scores", format!("{:?}", row.scores())) }
}

fn facts_weather(out: &mut Out, f: &mut Facts) {
    for hour in HOURS.into_iter().chain((0..40).map(|i| 60_759_360 + i * 511)) { f.say("month_of", SunkConvoyRow::month_of(hour)) }
    use replay_data::day_night::{forecast_feather, seasonal_direction, Defines, HourOperands, ProvinceClock};
    for i in 0..60i32 {
        let defines = Defines { gmt_offset: 20 * i - 300, south_pole_offset: -1000 * i64::from(i), north_pole_offset: 100_000 - 500 * i64::from(i), day_night_feather: 1500 * i64::from(i) };
        let clock = ProvinceClock::new([i * 97 % 5632, i * 61 % 2048], if i % 10 == 9 { [0, 0] } else { [5632, 2048] }, &defines);
        for hour in HOURS.into_iter().chain([60_759_365 + i * 731]) {
            match HourOperands::new(hour, &defines) {
                Ok(operands) => { let x = clock.update(&operands); f.say("province clock", (x.local_hour, (x.night_factor, x.icon_frame()))) }
                Err(why) => f.say("province clock", why),
            }
            f.say("nights", clock.forecast(seasonal_direction(hour), forecast_feather(defines.day_night_feather)));
        }
    }
    for keys in [&[][..], &[0], &[5], &[5, 5], &[3, 2], &[1, 2, 9]] {
        let modifiers = ProvinceWeatherModifiers { entries: keys.iter().map(|&key| ProvinceModifierEntry { key, value: 4 }).collect() };
        f.say("canonical", told(modifiers.canonical().map(|_| true)));
    }
    for row in out.drawn::<WeatherProvinceRow>("WeatherProvinces", 120, |_, _| {}) {
        f.say("temperature", told(row.temperature.record().map(|x| format!("{x:?}"))));
        f.say("clock", told(row.clock.state(row.id).map(|x| format!("{x:?}"))));
        f.say("clock canonical", told(row.clock.canonical().map(|x| format!("{x:?}"))));
        if let Recorded::Value(Some(modifiers)) = &row.modifiers {
            f.say("canonical", told(modifiers.canonical().map(|_| true)));
            for entry in &modifiers.entries { f.say("weather modifier", modifiers.get(entry.key)); f.say("weather modifier", modifiers.get(entry.key + 1)) }
        }
        if let Recorded::Value(Some(light)) = &row.daylight {
            let defines = replay_data::day_night::Defines { gmt_offset: 0, south_pole_offset: 0, north_pole_offset: 0, day_night_feather: 23_456 };
            for hour in HOURS { f.say("direction", told(light.direction(hour))) }
            f.say("feather", told(light.feather(&defines)));
        }
    }
}

fn facts_intelligence(out: &mut Out, f: &mut Facts) {
    let rows = out.drawn::<PropagandaEffortRow>("PropagandaEfforts", 40, |row, r| {
        row.slot = small(r, 6).into();
        row.sequence = if r.one_in(3) { u64::MAX } else { small(r, 9).into() };
        row.derived_drift = if row.sequence == u64::MAX { small(r, 2) } else { 0 };
        if row.derived_drift == 1 { row.stability = 0; row.war_support = 0 }
    });
    for slot in 0..8 { f.say("weekly_drift", PropagandaEffortRow::weekly_drift(&rows, slot)) }
    for row in out.drawn::<OperationCompletionRow>("OperationCompletions", 40, |_, _| {}) { f.say("description_refusal", row.description_refusal()) }
    let rows = out.drawn::<CountryIntelRow>("CountryIntel", 60, |row, r| row.owner_country = small(r, 5).into());
    f.say("native_counts", CountryIntelRow::native_counts(&rows).into_iter().collect::<Vec<_>>());
    for row in out.drawn::<IntelNetworkAuxiliaryRow>("IntelNetworkAuxiliary", 60, |row, r| { row.kind = small(r, 9); if r.one_in(2) { row.country = small(r, 3).into(); row.count_a = small(r, 3).into() } }) { f.say("label", row.label()) }
}

impl Show for () { fn show(&self, o: &mut String) { o.push('.') } }
impl Rnd for DivisionTemplateRow { fn rnd(r: &mut Random) -> Self { Self { template: Rnd::rnd(r), owner: Rnd::rnd(r), name: Rnd::rnd(r), name_key: Rnd::rnd(r), unit_type: Rnd::rnd(r) } } }
impl Fix for DivisionTemplateRow {}
impl Show for DivisionTemplateRow { fn show(&self, o: &mut String) { self.template.show(o); self.owner.show(o); self.name.show(o); self.name_key.show(o); self.unit_type.show(o) } }
impl Show for state::ScriptIdentity { fn show(&self, o: &mut String) { self.native_event.show(o); self.token.show(o) } }
impl Show for state::PendingEvent { fn show(&self, o: &mut String) { self.instance.show(o); o.push(' '); self.definition.show(o); self.originator.show(o); o.push(' '); self.due_hour.show(o); self.scopes.show(o) } }
impl Show for state::DelayedEvent { fn show(&self, o: &mut String) { self.instance.show(o); o.push(' '); self.definition.show(o); self.originator.show(o); o.push(' '); self.remaining.show(o); self.scopes.show(o) } }
impl Show for decisions::RetainedDecision {
    fn show(&self, o: &mut String) { self.instance.show(o); self.token.show(o); self.days.show(o); o.push(' '); self.lifecycle.show(o); o.push(' '); self.flags.show(o); self.country_target.show(o); self.numeric_target.show(o) }
}
impl Show for temperature::State { fn show(&self, o: &mut String) { for x in [self.temperature, self.drift, self.staged, self.working] { x.show(o); o.push(' ') } } }

fn traces(out: &mut Out) {
    let mut f = Facts { text: String::new(), count: 0 };
    let mut file = Vec::new();
    for game in 0..60 { script_game(out, &mut f, &mut file, game) }
    fs::write(out.folder.join("Script.drawn"), &file).unwrap();
    file.clear();
    for world in 0..12 { temperature_world(out, &mut f, &mut file, world) }
    fs::write(out.folder.join("Temperature.drawn"), &file).unwrap();
    println!("{} trace answers", f.count);
    fs::write(out.folder.join("traces.text"), f.text).unwrap();
}

fn country(r: &mut Random) -> EventFeedCountry { let id = 1 + r.next() as u32 % 3; EventFeedCountry { reference: id, id, instance: if r.one_in(20) { 2 } else { 1 } } }

fn script_events(r: &mut Random, plan: &mut Vec<(u8, u32)>, row: &mut EventFeedHistoryRow, sequence: &mut u64) {
    use EventFeedScriptChange as C;
    use decisions::{DecisionChange, Operation as Op};
    let tokens = [&b"alpha"[..], b"Alpha", b"beta", b"gamma"];
    row.script_tokens = tokens.concat();
    row.script_scopes = (0..3).map(|i| EventFeedScope { country: i + 1, ..Default::default() }).collect();
    let mut push = |r: &mut Random, change: Option<C>, own: EventFeedCountry| {
        let at = (r.next() % 4) as usize;
        let mut s = EventFeedScript {
            token_start: tokens[..at].iter().map(|x| x.len() as u32).sum(), token_len: tokens[at].len() as u32, scope_start: 0, scope_len: 0, native_event: None, instance: None, option: None, country_target: None, numeric_target: None,
            lifecycle: None, days: None, scope_unrecorded: false, token_unrecorded: false, change,
        };
        if let Some(C::Decision(d)) = change {
            if matches!(d.operation, Op::Store | Op::Erase | Op::Update | Op::PassCut) || (d.operation == Op::Ignore && r.one_in(2)) { s.instance = Some(1 + r.next() as u32 % 7) }
            if r.one_in(2) || d.operation == Op::RandomSet { s.days = Some((r.next() % 9) as i32 - 3) }
            if r.one_in(2) { s.lifecycle = Some((r.next() % 6) as i32) }
            if r.one_in(3) { s.country_target = Some(1 + r.next() as u32 % 3) }
            if r.one_in(4) { s.numeric_target = Some(5) }
            if d.operation == Op::Refused { s.days = None; s.lifecycle = None }
            if r.one_in(60) && d.operation != Op::Refused { s.token_unrecorded = true; s.token_len = 0 }
        } else {
            let stored = matches!(change, Some(C::PendingStored { .. } | C::DelayedStored { .. }));
            let removed = matches!(change, Some(C::PendingRemoved | C::DelayedRemoved { .. }));
            if stored { s.scope_start = r.next() as u32 % 2; s.scope_len = 1 + r.next() as u32 % 2; }
            if stored || removed { s.instance = Some(1 + r.next() as u32 % 6) }
            if stored || matches!(change, Some(C::FiredMember | C::FiredRemoved)) { s.native_event = Some(EventFeedEventIdentity { kind: 1, id: 1 + r.next() as u32 % 3 }) } else if change != Some(C::DelayedRefused) { s.token_len = 0; s.token_start = 0 }
            if r.one_in(80) && s.native_event.is_some() { s.token_unrecorded = true; s.token_len = 0 }
        }
        *sequence += 1 + r.next() % 3;
        row.events.push(EventFeedEvent {
            sequence: *sequence, generation: row.generation, hour: row.read_hour - (r.next() % 2) as i32, source: EventFeedSource::decode(&mut Decoder::new(&[17])).unwrap(),
            actor: own, target: country(r), cause: Recorded::NotRecorded, script: Some(s),
        });
    };
    for _ in 0..r.next() % 12 {
        let own = country(r);
        let d = |operation, container| DecisionChange::new(operation, container);
        if plan.is_empty() || r.one_in(12) { plan.push((small(r, 4), 1 + r.next() as u32 % 3)) }
        let (kind, id) = plan[r.next() as usize % plan.len()];
        let whole = EventFeedCountry { reference: id, id, instance: 1 };
        let c = small(r, 6);
        match (kind, r.next() % 14) {
            (0, 0) => { push(r, Some(C::PendingBaseline), own); for _ in 0..r.next() % 4 { let due_hour = r.next() as i32 % 100; push(r, Some(C::PendingStored { due_hour }), own) } if !r.one_in(5) { push(r, Some(C::PendingReady), own) } }
            (0, 1..=6) => { let due_hour = r.next() as i32 % 100; push(r, Some(C::PendingStored { due_hour }), own) }
            (0, _) => push(r, Some(C::PendingRemoved), own),
            (1, 0) => { push(r, Some(C::FiredBaseline), own); for _ in 0..r.next() % 4 { push(r, Some(C::FiredMember), own) } if !r.one_in(5) { push(r, Some(C::FiredReady), own) } }
            (1, 1..=7) => push(r, Some(C::FiredMember), own),
            (1, _) => push(r, Some(C::FiredRemoved), own),
            (2, 0) => { push(r, Some(C::DelayedBaseline), own); for _ in 0..r.next() % 4 { let remaining = r.next() as i32 % 9; push(r, Some(C::DelayedStored { remaining }), own) } if !r.one_in(5) { push(r, Some(C::DelayedReady), own) } }
            (2, 1) => push(r, Some(C::DelayedEmpty), own),
            (2, 2) => push(r, Some(C::DelayedRefused), own),
            (2, 3..=6) => { let remaining = r.next() as i32 % 9; push(r, Some(C::DelayedStored { remaining }), own) }
            (2, 7..=9) => { let (count, finished) = (r.next() as u32 % 4, r.one_in(2)); push(r, Some(C::DelayedAdvance { count, finished }), own) }
            (2, _) => { let iteration = r.one_in(2); let visited = iteration && r.one_in(2); push(r, Some(C::DelayedRemoved { iteration, visited }), own) }
            (_, 0) => {
                push(r, Some(C::Decision(d(Op::Baseline, 0))), whole);
                for _ in 0..r.next() % 8 { let c = small(r, 6); let flags = small(r, 8); push(r, Some(C::Decision(DecisionChange { flags, ..d(Op::Store, c) })), whole) }
                if !r.one_in(6) { push(r, Some(C::Decision(d(Op::Ready, 0))), whole) }
            }
            (_, 1..=3) => { let flags = if r.one_in(3) { decisions::MOVED } else { 0 } | small(r, 8); push(r, Some(C::Decision(DecisionChange { flags, ..d(Op::Store, c) })), whole) }
            (_, 4) => { let flags = [0, decisions::SWAP, decisions::ALL, decisions::ITERATION, decisions::ORDINAL][r.next() as usize % 5]; let ordinal = r.next() as u32 % 4; push(r, Some(C::Decision(DecisionChange { flags, ordinal, ..d(Op::Erase, c) })), whole) }
            (_, 5) => { let flags = small(r, 8); push(r, Some(C::Decision(DecisionChange { flags, ..d(Op::Update, c) })), whole) }
            (_, 6..=8) => {
                let ordinal = r.next() as u32 % 4;
                push(r, Some(C::Decision(DecisionChange { ordinal, ..d(Op::PassBegin, c) })), whole);
                if r.one_in(2) { let flags = small(r, 8); push(r, Some(C::Decision(DecisionChange { flags, ..d(Op::PassCut, c) })), whole) }
                if r.one_in(3) { push(r, Some(C::Decision(DecisionChange { flags: decisions::ITERATION, ..d(Op::Erase, c) })), whole) }
                if !r.one_in(6) { push(r, Some(C::Decision(d(Op::PassEnd, c))), whole) }
            }
            (_, 9) => { let ordinal = r.next() as u32 % 2; let op = if r.one_in(3) { Op::RandomSet } else { Op::RandomIncrement }; push(r, Some(C::Decision(DecisionChange { ordinal, ..d(op, 0) })), whole) }
            (_, 10..=11) => { let flags = [0, 0, decisions::REMOVE_REQUESTED, decisions::ALL, decisions::ALL | decisions::CLEAR_ALL_CANDIDATES][r.next() as usize % 5]; let c = small(r, 4); push(r, Some(C::Decision(DecisionChange { flags, ordinal: 1, ..d(Op::Candidate, c) })), whole) }
            (_, 12) => { let flags = small(r, 4); push(r, Some(C::Decision(DecisionChange { flags, ..d(Op::Ignore, c) })), whole) }
            (_, _) => { let op = [Op::Rebuild, Op::Invalidate, Op::Refused][if r.one_in(4) { 1 + r.next() as usize % 2 } else { 0 }]; let c = if op == Op::Refused { 0 } else { c }; push(r, Some(C::Decision(d(op, c))), whole) }
        }
    }
}

fn script_game(out: &mut Out, f: &mut Facts, file: &mut Vec<u8>, game: u64) {
    let mut held = state::ScriptEventState::default();
    let (mut hour, mut sequence, mut generation, mut plan, mut fresh) = (100, 5, 1 + game, vec![], 0);
    let wild = game % 5 == 4;
    let rare = if wild { 1 } else { 5 };
    for _ in 0..60 {
        let r = &mut out.r;
        hour += if r.one_in(25 * rare) { 2 } else { 1 };
        if r.one_in(40 * rare) { generation += 1; sequence = 0 }
        let mut row = EventFeedHistoryRow { generation, read_hour: hour, coverage: EventFeedCoverage::Complete, ..Default::default() };
        if wild || r.one_in(60) { script_events(r, &mut plan, &mut row, &mut sequence) } else { plausible_row(r, &held, &mut fresh, &mut row, &mut sequence) }
        let n = row.events.len() as u64;
        row.counts = Some(EventFeedCounts { acquired: n, settled: n, failed: 0, rejected: 0 });
        if r.one_in(15 * rare) { row.coverage = EventFeedCoverage::Partial }
        if r.one_in(40 * rare) { row.failure = Some(b"lost".to_vec()); row.counts = None; row.coverage = if r.one_in(2) { EventFeedCoverage::Unavailable } else { EventFeedCoverage::Partial } }
        if r.one_in(20 * rare) { row.script_refusals = small(r, 32) }
        row.windows = Recorded::Value(Default::default());
        let mut bytes = Vec::new();
        if encode_typed(std::slice::from_ref(&row), &mut bytes).is_err() { f.text.push_str("a row that can't be written\n"); continue }
        file.push(1);
        block(file, &bytes);
        f.say("observe", told(held.observe(&row)));
        f.say("hour", held.hour());
        f.say("pending", told(held.pending().map(<[_]>::to_vec)));
        f.say("fired", told(held.fired().map(<[_]>::to_vec)));
        for (own, _) in held.delayed_owners().collect::<Vec<_>>() { f.say("delayed", (own, told(held.delayed(own).map(<[_]>::to_vec)))) }
        for id in 0..4 { f.say("decisions", told(held.decisions(EventFeedCountry { reference: 0, id, instance: 0 }).map(|x| x.country))) }
        for own in held.decision_owners() {
            f.say("owner", (own.country, own.complete()));
            f.say("random", own.random_counts.iter().map(|x| (x.token.clone(), (x.target, x.count))).collect::<Vec<_>>());
            f.say("candidates", own.candidates.iter().map(|x| (x.0, (x.1.clone(), (x.2, x.3)))).collect::<Vec<_>>());
            f.say("ignored", own.ignored.iter().cloned().collect::<Vec<_>>());
            f.say("targets", own.target_countries.values().copied().collect::<Vec<_>>());
            for c in 0..7 { f.say("members", told(own.members(c).map(<[_]>::to_vec))) }
        }
    }
    file.push(0);
}

fn temperature_world(out: &mut Out, f: &mut Facts, file: &mut Vec<u8>, world: u32) {
    let count = 24 + world as usize;
    let broken = world % 4 == 3;
    let r = &mut out.r;
    let facts = TemperatureFacts {
        provinces: (0..count).map(|_| TemperatureFactProvince {
            active: !r.one_in(6), neighbours: (0..r.next() % 5).map(|_| r.next() as u32 % count as u32).collect(), region: if r.one_in(8) { None } else { Some(1 + r.next() as u32 % 4) },
            terrain: if r.one_in(5) { None } else { Some(small(r, 6).into()) }, terrain_refusal: if broken && r.one_in(20) { b"terrain unknown".to_vec() } else { vec![] },
        }).collect(),
        regions: (1..=if broken { 3 } else { 4 }).map(|region| TemperatureFactRegion {
            region,
            periods: (0..1 + r.next() % 3).map(|i| { let start = temperature::PERIOD_DEFAULT_DATE + (i as i32 * 2_900 + small(r, 100) as i32) * 1; TemperatureFactPeriod { start, end: start + 3_000 + small(r, 250) as i32, minimum: (r.next() % 2_000_000) as i64 - 1_500_000, maximum: (r.next() % 2_000_000) as i64 + 500_000 } }).collect(),
            refusal: if broken && r.one_in(6) { b"bound unported".to_vec() } else { vec![] },
        }).collect(),
        settings: TemperatureFactSettings {
            variation: (r.next() % 400_000) as i64, max_change: (r.next() % 900_000) as i64, smoothing: (r.next() % 90_000) as i64, change_smoothing: (r.next() % 90_000) as i64,
            provinces_per_update: [1, 7, 11, 100, -4][world as usize % 5], terrain: (0..4).map(|terrain| TemperatureFactTerrain { terrain, value: (r.next() % 1_400_000) as i64 - 700_000 }).collect(),
        },
    };
    let content = facts.content();
    let row = [TemperatureContentRow { slot: 0, content: Recorded::Value(facts) }];
    let mut bytes = Vec::new();
    encode_typed(&row, &mut bytes).unwrap();
    block(file, &bytes);
    f.say("content", temperature_facts_again(&content));
    let plan = temperature::Plan::new(&content);
    let planned = temperature::Planned::new(&content, &plan);
    let wild = world % 6 == 5;
    let anchored: Vec<temperature::State> = (0..count).map(|_| {
        let mut x = || if wild { i64::rnd(r) } else { (r.next() % 4_000_000) as i64 - 1_500_000 };
        temperature::State { temperature: x(), drift: x() / 9, staged: x(), working: x() / 7 }
    }).collect();
    let first = 60_759_360 + (r.next() % 9_000) as i32;
    let cursor = r.next() as i32 % count as i32;
    let cursor = cursor.abs();
    let seeds: Vec<Option<u32>> = (0..60).map(|_| if r.one_in(9) { None } else { Some(r.next() as u32) }).collect();
    let mut witnesses = vec![];
    let mut simulation = temperature::Simulation::new(first, cursor, anchored.clone());
    witnesses.push(simulation.witness());
    for &seed in &seeds {
        if simulation.advance(&content, seed).is_err() { break }
        witnesses.push(simulation.witness());
    }
    let mut memos = [temperature::Memo::default(), temperature::Memo::holding()];
    let mut at = 0usize;
    for frame in 0..70 {
        at = if frame % 11 == 10 { r.next() as usize % seeds.len() } else { at + 1 };
        if at > seeds.len() { at = 0 }
        let fault = if r.one_in(6) { [1, 2, 3, 4, 6, 7, 8, 9, 10, 11][r.next() as usize % 10] } else { 0 };
        let mut pass = TemperaturePass { anchor: first, cursor, anchor_seed: None, hours: seeds[..at].to_vec(), witness: TemperatureWitness::new(*witnesses.get(at).unwrap_or(&7)) };
        if fault == 1 { pass.witness = TemperatureWitness::new(1) }
        if fault == 2 && at > 2 { pass.hours[at / 2] = Some(99) }
        let hour = first + at as i32 + i32::from(fault == 3);
        let branch = if fault == 4 { 2 } else { 1 };
        let mut rows: Vec<WeatherProvinceRow> = anchored.iter().enumerate().map(|(slot, &state)| WeatherProvinceRow {
            id: slot as u32, temperature: ProvinceTemperature::anchored(state), temperature_pass: Recorded::Value((slot == 0 && fault != 6).then(|| pass.clone())), raw_mud: Recorded::Value(0), clock: DayNightClock::UPDATED,
            display: Recorded::Value(None), modifiers: Recorded::Value(None), daylight: Recorded::Value(None), static_modifiers: Recorded::Value(None), ..Default::default()
        }).collect();
        if fault == 7 { rows.remove(3); }
        let mut bytes = Vec::new();
        encode_typed(&rows, &mut bytes).unwrap();
        let lost: &[&str] = match fault { 8 => &["temperature_pass"], 9 | 10 => TOGETHER[0], 11 => TOGETHER[1], _ => &[] };
        let lacking: u64 = lost.iter().map(|name| 1 << WeatherProvinceRow::NAMES.iter().position(|x| x == name).unwrap()).sum();
        let every = if fault == 10 { 2 } else { 1 };
        for (at, row) in rows.iter_mut().enumerate() { if lacking != 0 && at % every == 0 { *row = without(row, lacking).unwrap() } }
        let known = !r.one_in(30);
        let changed = frame != 0 && r.one_in(2);
        file.push(1);
        file.extend_from_slice(&hour.to_le_bytes());
        file.push(branch as u8);
        file.push(changed.into());
        file.push(known.into());
        file.extend_from_slice(&lacking.to_le_bytes());
        file.push(every as u8);
        file.extend_from_slice(&(rows.len() as u32).to_le_bytes());
        block(file, &bytes);
        for memo in &mut memos {
            let answer = memo.states_changed(branch, hour, &rows[..], if known { Ok(&planned) } else { Err("nobody read it") }, if changed { Some(&[0u128][..]) } else { None }).map(<[_]>::to_vec);
            f.say("states", answer);
            f.say("changes", memo.changes().map(|x| x.iter().map(|x| (x.0, (x.1, x.2))).collect::<Vec<_>>()));
            f.say("held", memo.held() as u64);
            f.say("simulation", memo.simulation().map(|x| (x.hour, (x.cursor, x.witness()))));
        }
        if frame % 23 == 22 { memos[1].retain_held(|_, hour| hour % 3 != 0); f.say("kept", memos[1].held() as u64) }
    }
    file.push(0);
}

fn temperature_facts_again(content: &temperature::Content) -> TemperatureFacts { TemperatureFacts::of(content) }

struct Told<'a> { row: &'a mut EventFeedHistoryRow, sequence: &'a mut u64 }
const TOKENS: [&[u8]; 4] = [b"alpha", b"Alpha", b"beta", b"gamma"];
#[derive(Clone, Default)]
struct Deed { token: Option<usize>, instance: Option<u32>, event: Option<u32>, days: Option<i32>, lifecycle: Option<i32>, country: Option<u32>, number: Option<i32> }
fn token_of(token: &[u8]) -> Option<usize> { TOKENS.iter().position(|x| *x == token) }
impl Told<'_> {
    fn tell(&mut self, r: &mut Random, own: EventFeedCountry, change: EventFeedScriptChange, deed: Deed) {
        use EventFeedScriptChange as C;
        let stored = matches!(change, C::PendingStored { .. } | C::DelayedStored { .. });
        let script = EventFeedScript {
            token_start: deed.token.map_or(0, |at| TOKENS[..at].iter().map(|x| x.len() as u32).sum()), token_len: deed.token.map_or(0, |at| TOKENS[at].len() as u32),
            scope_start: if stored { r.next() as u32 % 2 } else { 0 }, scope_len: if stored { 1 + r.next() as u32 % 2 } else { 0 },
            native_event: deed.event.map(|id| EventFeedEventIdentity { kind: 1, id }), instance: deed.instance, option: None, country_target: deed.country, numeric_target: deed.number,
            lifecycle: deed.lifecycle, days: deed.days, scope_unrecorded: false, token_unrecorded: false, change: Some(change),
        };
        *self.sequence += 1 + r.next() % 3;
        let target = if matches!(change, C::Decision(_)) && r.one_in(2) { country(r) } else { own };
        self.row.events.push(EventFeedEvent {
            sequence: *self.sequence, generation: self.row.generation, hour: self.row.read_hour, source: EventFeedSource::decode(&mut Decoder::new(&[17])).unwrap(),
            actor: own, target, cause: Recorded::NotRecorded, script: Some(script),
        });
    }
}

fn plausible_row(r: &mut Random, held: &state::ScriptEventState, fresh: &mut u32, row: &mut EventFeedHistoryRow, sequence: &mut u64) {
    use EventFeedScriptChange as C;
    row.script_tokens = TOKENS.concat();
    row.script_scopes = (0..3).map(|i| EventFeedScope { country: i + 1, ..Default::default() }).collect();
    let mut told = Told { row, sequence };
    let nobody = EventFeedCountry { reference: 1, id: 1, instance: 1 };
    let mut new = || { *fresh += 1; Some(*fresh) };
    if !r.one_in(3) {
        match held.pending() {
            Err(_) => {
                told.tell(r, nobody, C::PendingBaseline, Deed::default());
                for _ in 0..r.next() % 4 { let due_hour = r.next() as i32 % 100; let deed = Deed { token: Some(r.next() as usize % 4), instance: new(), event: Some(1 + r.next() as u32 % 3), ..Default::default() }; told.tell(r, nobody, C::PendingStored { due_hour }, deed) }
                told.tell(r, nobody, C::PendingReady, Deed::default());
            }
            Ok(list) if !list.is_empty() && r.one_in(2) => { let instance = Some(list[r.next() as usize % list.len()].instance); told.tell(r, nobody, C::PendingRemoved, Deed { instance, ..Default::default() }) }
            Ok(_) => { let due_hour = r.next() as i32 % 100; let deed = Deed { token: Some(r.next() as usize % 4), instance: new(), event: Some(1 + r.next() as u32 % 3), ..Default::default() }; told.tell(r, nobody, C::PendingStored { due_hour }, deed) }
        }
    }
    if !r.one_in(3) {
        match held.fired() {
            Err(_) => {
                told.tell(r, nobody, C::FiredBaseline, Deed::default());
                for _ in 0..r.next() % 4 { let deed = Deed { token: Some(r.next() as usize % 4), event: Some(1 + r.next() as u32 % 3), ..Default::default() }; told.tell(r, nobody, C::FiredMember, deed) }
                told.tell(r, nobody, C::FiredReady, Deed::default());
            }
            Ok(list) if !list.is_empty() && r.one_in(2) => { let x = &list[r.next() as usize % list.len()]; let deed = Deed { token: token_of(&x.token), event: Some(x.native_event.id), ..Default::default() }; told.tell(r, nobody, C::FiredRemoved, deed) }
            Ok(_) => { let deed = Deed { token: Some(r.next() as usize % 4), event: Some(1 + r.next() as u32 % 3), ..Default::default() }; told.tell(r, nobody, C::FiredMember, deed) }
        }
    }
    for id in 1..=3 {
        let own = EventFeedCountry { reference: id, id, instance: 1 };
        if !r.one_in(3) { plausible_timers(r, &mut told, own, held.delayed(own).ok(), &mut new) }
        if !r.one_in(4) { plausible_decisions(r, &mut told, own, held.decisions(own).ok(), &mut new) }
    }
}

fn plausible_timers(r: &mut Random, told: &mut Told<'_>, own: EventFeedCountry, list: Option<&[state::DelayedEvent]>, new: &mut impl FnMut() -> Option<u32>) {
    use EventFeedScriptChange as C;
    let mut store = |r: &mut Random, told: &mut Told<'_>| { let remaining = r.next() as i32 % 9; let deed = Deed { token: Some(r.next() as usize % 4), instance: new(), event: Some(1 + r.next() as u32 % 3), ..Default::default() }; told.tell(r, own, C::DelayedStored { remaining }, deed) };
    let Some(list) = list else {
        if r.one_in(5) { return told.tell(r, own, C::DelayedEmpty, Deed::default()) }
        told.tell(r, own, C::DelayedBaseline, Deed::default());
        for _ in 0..r.next() % 5 { store(r, told) }
        return told.tell(r, own, C::DelayedReady, Deed::default());
    };
    let n = list.len();
    let gone = |at: usize| Deed { instance: Some(list[at].instance), ..Default::default() };
    match r.next() % 8 {
        0..=2 => store(r, told),
        3 => told.tell(r, own, C::DelayedAdvance { count: n as u32, finished: true }, Deed::default()),
        4 | 5 if n > 1 => {
            let k = 1 + r.next() as usize % (n - 1);
            told.tell(r, own, C::DelayedAdvance { count: k as u32, finished: false }, Deed::default());
            let (visited, plain) = (r.one_in(2), r.one_in(5));
            let at = if visited { k - 1 } else { k };
            if plain { told.tell(r, own, C::DelayedRemoved { iteration: false, visited: false }, gone(at)) } else { told.tell(r, own, C::DelayedRemoved { iteration: true, visited }, gone(at)) }
            let cursor = if visited && !plain { k - 1 } else { k };
            if r.one_in(3) { store(r, told); told.tell(r, own, C::DelayedAdvance { count: (n - cursor) as u32, finished: true }, Deed::default()) }
            else { told.tell(r, own, C::DelayedAdvance { count: (n - 1 - cursor.min(n - 1)) as u32, finished: true }, Deed::default()) }
        }
        6 if n > 0 => { let at = r.next() as usize % n; told.tell(r, own, C::DelayedRemoved { iteration: false, visited: false }, gone(at)) }
        7 if r.one_in(5) => told.tell(r, own, C::DelayedRefused, Deed { token: Some(2), ..Default::default() }),
        _ => store(r, told),
    }
}

fn plausible_decisions(r: &mut Random, told: &mut Told<'_>, own: EventFeedCountry, state: Option<&decisions::DecisionState>, new: &mut impl FnMut() -> Option<u32>) {
    use decisions::{DecisionChange, Operation as Op};
    let mut tell = |r: &mut Random, operation: Op, container: u8, flags: u8, ordinal: u32, deed: Deed| told.tell(r, own, EventFeedScriptChange::Decision(DecisionChange { operation, container, flags, ordinal, political_power: None }), deed);
    let words = |r: &mut Random, instance: Option<u32>| Deed {
        token: Some(r.next() as usize % 4), instance, event: None, days: if r.one_in(6) { None } else { Some(r.next() as i32 % 6) }, lifecycle: Some((r.next() % 5) as i32),
        country: if r.one_in(3) { Some(1 + r.next() as u32 % 3) } else { None }, number: if r.one_in(4) { Some(r.next() as i32 % 50) } else { None },
    };
    let Some(state) = state else {
        tell(r, Op::Baseline, 0, 0, 0, Deed::default());
        for _ in 0..4 + r.next() % 12 { let (c, flags, instance) = (small(r, 6), small(r, 8), new()); let deed = words(r, instance); tell(r, Op::Store, c, flags, 0, deed) }
        return tell(r, Op::Ready, 0, 0, 0, Deed::default());
    };
    let c = small(r, 6);
    let list = state.members(c).unwrap();
    let n = list.len() as u32;
    let at = if n == 0 { 0 } else { r.next() as u32 % n };
    let known = |at: u32| Deed { token: token_of(&list[at as usize].token), instance: Some(list[at as usize].instance), ..Default::default() };
    match r.next() % 16 {
        0 | 1 => { let (flags, instance) = (small(r, 8), new()); let deed = words(r, instance); tell(r, Op::Store, c, flags, 0, deed) }
        2 if n > 0 => { let (to, flags) = (small(r, 6), decisions::MOVED | small(r, 8)); let deed = words(r, Some(list[at as usize].instance)); tell(r, Op::Store, to, flags, 0, deed) }
        3 if n > 0 => { let flags = if r.one_in(2) { decisions::SWAP } else { 0 }; tell(r, Op::Erase, c, flags, 0, known(at)) }
        4 if n > 0 => { let flags = decisions::ORDINAL | if r.one_in(2) { decisions::SWAP } else { 0 }; tell(r, Op::Erase, c, flags, at, known(0)) }
        5 if n > 0 && c == 0 => { let flags = decisions::ALL | if r.one_in(2) { decisions::SWAP } else { 0 }; tell(r, Op::Erase, c, flags, 0, known(at)) }
        6 if n > 0 => { let flags = small(r, 8); let mut deed = words(r, Some(list[at as usize].instance)); if r.one_in(3) { deed.lifecycle = None } tell(r, Op::Update, c, flags, 0, deed) }
        7..=9 => { tell(r, Op::PassBegin, c, 0, n, Deed::default()); tell(r, Op::PassEnd, c, 0, 0, Deed::default()) }
        10 | 11 if n > 0 => {
            tell(r, Op::PassBegin, c, 0, n, Deed::default());
            let deed = words(r, Some(list[at as usize].instance));
            tell(r, Op::PassCut, c, 0, 0, deed);
            match r.next() % 5 {
                0 => { let flags = decisions::ITERATION | if r.one_in(2) { decisions::SWAP } else { 0 }; tell(r, Op::Erase, c, flags, 0, known(at)) }
                1 => { let to = (c + 1 + small(r, 5)) % 6; let deed = words(r, Some(list[at as usize].instance)); tell(r, Op::Store, to, decisions::MOVED | decisions::ITERATION, 0, deed) }
                2 => { let instance = new(); let deed = words(r, instance); tell(r, Op::Store, c, 0, 0, deed) }
                3 => { tell(r, Op::PassBegin, c, 0, n, Deed::default()); tell(r, Op::PassEnd, c, 0, 0, Deed::default()) }
                _ => {}
            }
            tell(r, Op::PassEnd, c, 0, 0, Deed::default());
        }
        12 => { let op = if r.one_in(3) { Op::RandomSet } else { Op::RandomIncrement }; let deed = Deed { token: Some(r.next() as usize % 4), days: Some(r.next() as i32 % 9), ..Default::default() }; let ordinal = r.next() as u32 % 2; tell(r, op, 0, 0, ordinal, deed) }
        13 => {
            let flags = [0, 0, 0, decisions::REMOVE_REQUESTED, decisions::ALL, decisions::ALL | decisions::CLEAR_ALL_CANDIDATES][r.next() as usize % 6];
            let (c, ordinal, deed) = (small(r, 4), r.next() as u32 % 2, Deed { token: Some(r.next() as usize % 4), country: if r.one_in(2) { Some(2) } else { None }, ..Default::default() });
            tell(r, Op::Candidate, c, flags, ordinal, deed)
        }
        14 => { let flags = small(r, 4); let deed = if n > 0 && r.one_in(2) { known(at) } else { Deed { token: Some(r.next() as usize % 4), ..Default::default() } }; tell(r, Op::Ignore, c, flags, 0, deed) }
        15 if r.one_in(4) => tell(r, Op::Invalidate, 0, 0, 0, Deed::default()),
        _ => tell(r, Op::Rebuild, 3, 0, 0, Deed::default()),
    }
}
