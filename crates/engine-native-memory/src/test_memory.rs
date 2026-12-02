use crate::{
    Memory,
    country_identity::{AuthenticatedRoster, Country, ReservedCountryObservation},
    memory::{RecordLayout, RecordSources, SliceMemory},
    modifier_cache::{PassDefinitions, Value},
    read_counts::{CountedMemory, ReadCounts},
    read_plan::{Outcome, PreparedPlan},
};
use std::mem::MaybeUninit;

pub trait Source {
    fn take_deferred_reads(&self) -> ReadCounts;
    fn add_deferred_reads(&self, reads: ReadCounts);
    fn copy(&self, address: usize, destination: &mut [u8]) -> bool;
    fn copy_uninit<'a>(
        &self,
        address: usize,
        destination: &'a mut [MaybeUninit<u8>],
    ) -> Option<&'a mut [u8]>;
    fn prefetch(&self, address: usize, len: usize);
    fn execute_read_plan(&self, plan: &PreparedPlan, destination: &mut [u8]) -> Option<Outcome>;
    fn immutable_view(&self, address: usize, len: usize) -> Option<SliceMemory<'_>>;
    fn authenticated_countries(
        &self,
        base: usize,
        game_state: usize,
    ) -> Option<AuthenticatedRoster<'_>>;
    fn authenticated_reserved_country(
        &self,
        base: usize,
        game_state: usize,
    ) -> Option<Result<Country, &'static str>>;
    fn authenticated_reserved_country_observation(
        &self,
        base: usize,
        game_state: usize,
    ) -> Option<ReservedCountryObservation>;
    fn modifier_accumulator_value(
        &self,
        address: usize,
        key: u32,
    ) -> Option<Result<Value, &'static str>>;
    fn modifier_definitions(&self) -> Option<&PassDefinitions>;
    fn core_supply_access(
        &self,
        base: usize,
        game_state: usize,
        owner_raw: u32,
        area: usize,
    ) -> Option<Result<bool, &'static str>>;
    fn movement_primary_root(
        &self,
        base: usize,
        member: usize,
    ) -> Option<Result<usize, &'static str>>;
    fn copy_records(
        &self,
        sources: RecordSources<'_>,
        layout: &RecordLayout<'_>,
        destination: &mut [u8],
    ) -> usize;
}

impl<M: Memory> Source for M {
    fn take_deferred_reads(&self) -> ReadCounts {
        Memory::take_deferred_reads(self)
    }

    fn add_deferred_reads(&self, reads: ReadCounts) {
        Memory::add_deferred_reads(self, reads);
    }

    fn copy(&self, address: usize, destination: &mut [u8]) -> bool {
        Memory::copy(self, address, destination)
    }

    fn copy_uninit<'a>(
        &self,
        address: usize,
        destination: &'a mut [MaybeUninit<u8>],
    ) -> Option<&'a mut [u8]> {
        Memory::copy_uninit(self, address, destination)
    }

    fn prefetch(&self, address: usize, len: usize) {
        Memory::prefetch(self, address, len);
    }

    fn execute_read_plan(&self, plan: &PreparedPlan, destination: &mut [u8]) -> Option<Outcome> {
        Memory::execute_read_plan(self, plan, destination)
    }

    fn immutable_view(&self, address: usize, len: usize) -> Option<SliceMemory<'_>> {
        Memory::immutable_view(self, address, len)
    }

    fn authenticated_countries(
        &self,
        base: usize,
        game_state: usize,
    ) -> Option<AuthenticatedRoster<'_>> {
        Memory::authenticated_countries(self, base, game_state)
    }

    fn authenticated_reserved_country(
        &self,
        base: usize,
        game_state: usize,
    ) -> Option<Result<Country, &'static str>> {
        Memory::authenticated_reserved_country(self, base, game_state)
    }

    fn authenticated_reserved_country_observation(
        &self,
        base: usize,
        game_state: usize,
    ) -> Option<ReservedCountryObservation> {
        Memory::authenticated_reserved_country_observation(self, base, game_state)
    }

    fn modifier_accumulator_value(
        &self,
        address: usize,
        key: u32,
    ) -> Option<Result<Value, &'static str>> {
        Memory::modifier_accumulator_value(self, address, key)
    }

    fn modifier_definitions(&self) -> Option<&PassDefinitions> {
        Memory::modifier_definitions(self)
    }

    fn core_supply_access(
        &self,
        base: usize,
        game_state: usize,
        owner_raw: u32,
        area: usize,
    ) -> Option<Result<bool, &'static str>> {
        Memory::core_supply_access(self, base, game_state, owner_raw, area)
    }

    fn movement_primary_root(
        &self,
        base: usize,
        member: usize,
    ) -> Option<Result<usize, &'static str>> {
        Memory::movement_primary_root(self, base, member)
    }

    fn copy_records(
        &self,
        sources: RecordSources<'_>,
        layout: &RecordLayout<'_>,
        destination: &mut [u8],
    ) -> usize {
        Memory::copy_records(self, sources, layout, destination)
    }
}

pub struct Erased<'a>(&'a dyn Source);

impl Memory for Erased<'_> {
    fn take_deferred_reads(&self) -> ReadCounts {
        self.0.take_deferred_reads()
    }

    fn add_deferred_reads(&self, reads: ReadCounts) {
        self.0.add_deferred_reads(reads);
    }

    fn copy(&self, address: usize, destination: &mut [u8]) -> bool {
        self.0.copy(address, destination)
    }

    fn copy_uninit<'a>(
        &self,
        address: usize,
        destination: &'a mut [MaybeUninit<u8>],
    ) -> Option<&'a mut [u8]> {
        self.0.copy_uninit(address, destination)
    }

    fn prefetch(&self, address: usize, len: usize) {
        self.0.prefetch(address, len);
    }

    fn execute_read_plan(&self, plan: &PreparedPlan, destination: &mut [u8]) -> Option<Outcome> {
        self.0.execute_read_plan(plan, destination)
    }

    fn immutable_view(&self, address: usize, len: usize) -> Option<SliceMemory<'_>> {
        self.0.immutable_view(address, len)
    }

    fn authenticated_countries(
        &self,
        base: usize,
        game_state: usize,
    ) -> Option<AuthenticatedRoster<'_>> {
        self.0.authenticated_countries(base, game_state)
    }

    fn authenticated_reserved_country(
        &self,
        base: usize,
        game_state: usize,
    ) -> Option<Result<Country, &'static str>> {
        self.0.authenticated_reserved_country(base, game_state)
    }

    fn authenticated_reserved_country_observation(
        &self,
        base: usize,
        game_state: usize,
    ) -> Option<ReservedCountryObservation> {
        self.0
            .authenticated_reserved_country_observation(base, game_state)
    }

    fn modifier_accumulator_value(
        &self,
        address: usize,
        key: u32,
    ) -> Option<Result<Value, &'static str>> {
        self.0.modifier_accumulator_value(address, key)
    }

    fn modifier_definitions(&self) -> Option<&PassDefinitions> {
        self.0.modifier_definitions()
    }

    fn core_supply_access(
        &self,
        base: usize,
        game_state: usize,
        owner_raw: u32,
        area: usize,
    ) -> Option<Result<bool, &'static str>> {
        self.0.core_supply_access(base, game_state, owner_raw, area)
    }

    fn movement_primary_root(
        &self,
        base: usize,
        member: usize,
    ) -> Option<Result<usize, &'static str>> {
        self.0.movement_primary_root(base, member)
    }

    fn copy_records(
        &self,
        sources: RecordSources<'_>,
        layout: &RecordLayout<'_>,
        destination: &mut [u8],
    ) -> usize {
        self.0.copy_records(sources, layout, destination)
    }
}

pub enum TestMemory<'a> {
    Plain(Erased<'a>),
    Counted(CountedMemory<Erased<'a>>),
}

impl<'a> TestMemory<'a> {
    pub fn new<M: Memory>(source: &'a M) -> Self {
        Self::Plain(Erased(source))
    }

    pub fn counted<M: Memory>(source: &'a M) -> Self {
        Self::Counted(CountedMemory::new(Erased(source)))
    }
}

macro_rules! each {
    ($memory:expr, $inner:ident => $body:expr) => {
        match $memory {
            TestMemory::Plain($inner) => $body,
            TestMemory::Counted($inner) => $body,
        }
    };
}

impl Memory for TestMemory<'_> {
    fn take_deferred_reads(&self) -> ReadCounts {
        each!(self, memory => Memory::take_deferred_reads(memory))
    }

    fn add_deferred_reads(&self, reads: ReadCounts) {
        each!(self, memory => Memory::add_deferred_reads(memory, reads));
    }

    fn copy(&self, address: usize, destination: &mut [u8]) -> bool {
        each!(self, memory => Memory::copy(memory, address, destination))
    }

    fn copy_uninit<'a>(
        &self,
        address: usize,
        destination: &'a mut [MaybeUninit<u8>],
    ) -> Option<&'a mut [u8]> {
        each!(self, memory => Memory::copy_uninit(memory, address, destination))
    }

    fn prefetch(&self, address: usize, len: usize) {
        each!(self, memory => Memory::prefetch(memory, address, len));
    }

    fn read_scalar<T: crate::memory::Raw>(&self, address: usize) -> Option<T> {
        each!(self, memory => Memory::read_scalar(memory, address))
    }

    fn execute_read_plan(&self, plan: &PreparedPlan, destination: &mut [u8]) -> Option<Outcome> {
        each!(self, memory => Memory::execute_read_plan(memory, plan, destination))
    }

    fn immutable_view(&self, address: usize, len: usize) -> Option<SliceMemory<'_>> {
        each!(self, memory => Memory::immutable_view(memory, address, len))
    }

    fn authenticated_countries(
        &self,
        base: usize,
        game_state: usize,
    ) -> Option<AuthenticatedRoster<'_>> {
        each!(self, memory => Memory::authenticated_countries(memory, base, game_state))
    }

    fn authenticated_reserved_country(
        &self,
        base: usize,
        game_state: usize,
    ) -> Option<Result<Country, &'static str>> {
        each!(self, memory => Memory::authenticated_reserved_country(memory, base, game_state))
    }

    fn authenticated_reserved_country_observation(
        &self,
        base: usize,
        game_state: usize,
    ) -> Option<ReservedCountryObservation> {
        each!(self, memory => Memory::authenticated_reserved_country_observation(memory, base, game_state))
    }

    fn modifier_accumulator_value(
        &self,
        address: usize,
        key: u32,
    ) -> Option<Result<Value, &'static str>> {
        each!(self, memory => Memory::modifier_accumulator_value(memory, address, key))
    }

    fn modifier_definitions(&self) -> Option<&PassDefinitions> {
        each!(self, memory => Memory::modifier_definitions(memory))
    }

    fn core_supply_access(
        &self,
        base: usize,
        game_state: usize,
        owner_raw: u32,
        area: usize,
    ) -> Option<Result<bool, &'static str>> {
        each!(self, memory => Memory::core_supply_access(memory, base, game_state, owner_raw, area))
    }

    fn movement_primary_root(
        &self,
        base: usize,
        member: usize,
    ) -> Option<Result<usize, &'static str>> {
        each!(self, memory => Memory::movement_primary_root(memory, base, member))
    }

    fn copy_scattered<const N: usize>(
        &self,
        addresses: [usize; N],
        destinations: &mut [&mut [u8]; N],
    ) -> usize {
        each!(self, memory => Memory::copy_scattered(memory, addresses, destinations))
    }

    fn copy_scattered_prefetched<const N: usize>(
        &self,
        addresses: [usize; N],
        destinations: &mut [&mut [u8]; N],
    ) -> usize {
        each!(self, memory => Memory::copy_scattered_prefetched(memory, addresses, destinations))
    }

    fn copy_records(
        &self,
        sources: RecordSources<'_>,
        layout: &RecordLayout<'_>,
        destination: &mut [u8],
    ) -> usize {
        each!(self, memory => Memory::copy_records(memory, sources, layout, destination))
    }
}
