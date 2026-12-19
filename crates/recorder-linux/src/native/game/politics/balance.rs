use super::super::{
    cores,
    modifiers::{COUNTRY_MODIFIERS, Modifiers},
};
use super::stability::sources::{STATIC_MODIFIER, STATIC_NAME};
use super::{Block, Country, Game, Result, Snapshot, TableId, TableRows};
use engine_executable::modifier_keys::{POWER_BALANCE_DAILY, POWER_BALANCE_WEEKLY};
use engine_native::{cgame_state, modifier_accumulator};
use engine_native_memory::{cpdx_array::Array, modifier_cache::Value};
use engine_power_balance::{
    power_balance_definition as definition, power_balance_gfx_override as gfx,
    power_balance_manager as manager, power_balance_record as record, power_balance_side as side,
};
use engine_sites::Rva;
use replay_data::rows::{
    PowerBalanceMemberRow, PowerBalanceModifierBreakdownRow, PowerBalanceOverrideRow,
    PowerBalanceRangeRow, PowerBalanceRow,
};

const MANAGER: usize = 0x448;
const MANAGER_TYPE: Rva = Rva(0x43ade38);
const RECORD: Rva = Rva(0x43addd8);
const DEFINITION: Rva = Rva(0x43ae1c8);
const SIDE: Rva = Rva(0x43ae300);
const EMPTY_SIDE: Rva = Rva(0x43ae608);
const RANGE: Rva = Rva(0x43ae260);
const EMPTY_RANGE: Rva = Rva(0x43ae588);
const RECORD_STRIDE: usize = 0x180;
const MODIFIERS: usize = 0x50;
const RANGE_NAME: usize = 0x708;
const OVERRIDES: usize = 0x168;

#[derive(Default)]
struct Balances {
    records: Vec<PowerBalanceRow>,
    members: Vec<PowerBalanceMemberRow>,
    ranges: Vec<PowerBalanceRangeRow>,
    overrides: Vec<PowerBalanceOverrideRow>,
}

impl Game {
    pub(super) fn power_balances(
        &self,
        state: usize,
        countries: &[Country],
        snapshot: &mut Snapshot,
    ) {
        let roster = self.balance_roster(state);
        snapshot.group(
            [
                TableId::PowerBalances,
                TableId::PowerBalanceMembers,
                TableId::PowerBalanceRanges,
                TableId::PowerBalanceOverrides,
            ],
            roster.and_then(|records| self.balance_tables(state, countries, records)),
        );
        snapshot.record(
            TableId::PowerBalanceModifierBreakdowns,
            roster.and_then(|records| self.balance_modifiers(records)),
        );
    }

    fn balance_roster(&self, state: usize) -> Result<Array> {
        let system = self.pointer(state, MANAGER)?;
        self.check(
            system,
            MANAGER_TYPE,
            "native power balance manager type mismatch",
        )?;
        self.array(system, manager::RECORDS, RECORD_STRIDE)
    }

    fn balance_tables(
        &self,
        state: usize,
        countries: &[Country],
        records: Array,
    ) -> Result<[TableRows; 4]> {
        let links = cores::words(self, self.array(state, cgame_state::COUNTRY_LINKS, 4)?)?;
        let registry = Modifiers::read(self)?;
        let daily =
            registry.operands(self, POWER_BALANCE_DAILY, b"MODIFIER_POWER_BALANCE_DAILY")?;
        let weekly =
            registry.operands(self, POWER_BALANCE_WEEKLY, b"MODIFIER_POWER_BALANCE_WEEKLY")?;
        if daily.selector != 0 || weekly.selector != 0 {
            return Err("native power balance depends on a feature callback");
        }
        let mut out = Balances::default();
        for ordinal in 0..records.count {
            let address = records
                .element(ordinal, RECORD_STRIDE)
                .ok_or("invalid native power balance record")?;
            let body = Block::<RECORD_STRIDE>::read(self, address)?;
            if body.pointer(0)? != self.site(RECORD)? || body.0[record::VALID] == 0 {
                return Err("native power balance record type or validity mismatch");
            }
            let definition = body.pointer(record::DEFINITION)?;
            self.check(
                definition,
                DEFINITION,
                "native power balance definition type mismatch",
            )?;
            let side = |offset| {
                let pointer = body.pointer(offset)?;
                let class = self.pointer(pointer, 0)?;
                if class != self.site(SIDE)? && class != self.site(EMPTY_SIDE)? {
                    return Err("native power balance side type mismatch");
                }
                self.text(pointer + side::IDENTITY)
            };
            out.records.push(PowerBalanceRow {
                ordinal,
                value_raw: body.field(record::VALUE)?,
                balance: self.text(definition + definition::IDENTITY)?,
                left: side(record::LEFT_SIDE)?,
                right: side(record::RIGHT_SIDE)?,
                trending: side(record::TRENDING_SIDE)?,
                active_range: self.balance_range(body.pointer(record::ACTIVE_RANGE)?)?,
            });
            let members = self.array(address, record::MEMBERS, record::MEMBER_STRIDE)?;
            for (index, raw) in cores::words(self, members)?.into_iter().enumerate() {
                let slot = *links
                    .get(raw as usize)
                    .ok_or("native power balance member outside links")?;
                let owner = countries
                    .iter()
                    .find(|country| country.canonical_slot == slot)
                    .ok_or("native power balance member outside roster")?;
                let mut values = [Value::default(); 2];
                modifier_accumulator::lookup_many_at(
                    self,
                    owner.pointer + COUNTRY_MODIFIERS,
                    &[POWER_BALANCE_DAILY, POWER_BALANCE_WEEKLY],
                    &mut values,
                )?;
                out.members.push(PowerBalanceMemberRow {
                    record: ordinal,
                    ordinal: index as u32,
                    country: raw,
                    daily_raw: values[0].raw,
                    weekly_raw: values[1].raw,
                    daily_present: values[0].present,
                    weekly_present: values[1].present,
                    daily_flags: daily.flags,
                    weekly_flags: weekly.flags,
                });
            }
            for (index, pointer) in self
                .pointers(address, record::RANGES)?
                .into_iter()
                .enumerate()
            {
                out.ranges.push(PowerBalanceRangeRow {
                    record: ordinal,
                    ordinal: index as u32,
                    identity: self.balance_range(pointer)?,
                });
            }
            let overrides = self.array(address, OVERRIDES, gfx::STRIDE)?;
            for index in 0..overrides.count {
                let item = overrides
                    .element(index, gfx::STRIDE)
                    .ok_or("invalid native power balance override")?;
                out.overrides.push(PowerBalanceOverrideRow {
                    record: ordinal,
                    ordinal: index,
                    side: self.text(item + gfx::SIDE)?,
                    gfx: self.text(item + gfx::GFX)?,
                });
            }
        }
        Ok([
            TableRows::PowerBalances(out.records),
            TableRows::PowerBalanceMembers(out.members),
            TableRows::PowerBalanceRanges(out.ranges),
            TableRows::PowerBalanceOverrides(out.overrides),
        ])
    }

    fn balance_range(&self, pointer: usize) -> Result<Vec<u8>> {
        let class = self.pointer(pointer, 0)?;
        if class != self.site(RANGE)? && class != self.site(EMPTY_RANGE)? {
            return Err("native power balance range type mismatch");
        }
        self.text(pointer + RANGE_NAME)
    }

    fn balance_modifiers(&self, records: Array) -> Result<TableRows> {
        let mut rows = Vec::new();
        for record in 0..records.count {
            let address = records
                .element(record, RECORD_STRIDE)
                .ok_or("native power balance source outside roster")?;
            self.check(
                address,
                RECORD,
                "native power balance source record type mismatch",
            )?;
            let mut sources = Vec::new();
            for pointer in self.pointers(address, MODIFIERS)? {
                self.check(
                    pointer,
                    STATIC_MODIFIER,
                    "native power balance modifier type mismatch",
                )?;
                sources.push(self.text(pointer + STATIC_NAME)?);
            }
            rows.push(PowerBalanceModifierBreakdownRow {
                record,
                sources,
                ..Default::default()
            });
        }
        Ok(TableRows::PowerBalanceModifierBreakdowns(rows))
    }
}
