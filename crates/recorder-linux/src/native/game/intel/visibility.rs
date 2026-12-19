use super::super::{DATE, PERSISTENT_DATE, STATE, modifiers::Modifiers, naval, read_blocks};
use super::{
    Array, Block, Country, Game, Result, Rva, Snapshot, TableId, TableRows, cgame_state,
    country_slot,
};
use engine_events::{
    cincoming_diplomatic_action as incoming, diplomatic_action_body as action,
    incoming_diplomatic_action_queue as queue,
};
use engine_intelligence::ccountry_collaboration_data as collaboration;
use engine_native::{ccountry, cstate, cunit, cwar_relation::goals, modifier_accumulator};
use engine_native_memory::pdx_robin_hood_table;
use engine_native_parts::cdiplomacy_status_layout as diplomacy;
use engine_visibility::{
    unit_viewer_entry as entry,
    visibility_inputs::{NETWORK_MODIFIER, UNIT_MODIFIER},
};
use replay_data::rows::{
    CapitulationRow, CountryVisibilityRow, IncomingDiplomaticActionRow, Recorded,
    StateVisibilityRow, UnitIntelRow,
};

pub(super) const STATE_ID: usize = 0x48;
const INCOMING_QUEUE: usize = 0xfd0;
const QUEUE: Rva = Rva(0x4374350);
const ACTION: Rva = Rva(0x43742d0);
const WAR_GOAL: Rva = Rva(0x448f718);
const CAPITULATED: usize = 0x318;
const CAPITULATION_DATE: usize = 0x320;
const HELD_CORE_WEIGHT: usize = 0x1300;
const HELD_TERRITORY_WEIGHT: usize = 0x1304;
const TOTAL_CORE_WEIGHT: usize = 0x1308;
const TOTAL_TERRITORY_WEIGHT: usize = 0x130c;
const COLLABORATION: usize = 0xfb0;
const STATUS: Rva = Rva(0x44299a8);
const PAIR: Rva = Rva(0x4429a08);
const STATUS_OWNER: usize = 0x38;
const BY_TARGET: usize = 8;
const SURRENDER_LIMIT: u32 = 0x92;
const FORCED_LIMIT: u32 = 0x93;
const MAX_LIMIT_OFFSET: u32 = 0x94;

impl Game {
    pub(super) fn visibility(
        &self,
        state: usize,
        countries: &[Country],
        links: Array,
        hour: i32,
        full: bool,
        snapshot: &mut Snapshot,
    ) {
        snapshot.record(TableId::UnitIntel, self.unit_intel(countries));
        let registry = Modifiers::read(self);
        snapshot.scheduled(TableId::CountryVisibility, hour, full, || {
            let operands =
                registry?.operands(self, UNIT_MODIFIER, b"MODIFIER_INTEL_FROM_COMBAT_FACTOR")?;
            let mut rows = Vec::new();
            for country in countries {
                let [unit_modifier] =
                    self.country_modifiers(country.pointer, [UNIT_MODIFIER], [operands])?;
                if unit_modifier != 0 {
                    rows.push(CountryVisibilityRow {
                        country: country.id,
                        unit_modifier,
                    });
                }
            }
            Ok(TableRows::CountryVisibility(rows))
        });
        snapshot.scheduled(TableId::StateVisibility, hour, full, || {
            let operands =
                registry?.operands(self, NETWORK_MODIFIER, b"MODIFIER_LOCAL_INTEL_TO_ENEMIES")?;
            let states = self.slots(state, cgame_state::STATES)?;
            let mut rows = Vec::new();
            read_blocks(
                self.pid,
                &states,
                |slot, pointer, body: Block<{ cstate::CONTROLLER + 4 }>| {
                    if slot == 0 {
                        return Ok(());
                    }
                    let state = body.field::<u32>(STATE_ID)?;
                    if body.pointer(0)? != self.site(STATE)? || state as usize != slot {
                        return Err("native visibility state identity mismatch");
                    }
                    let country = body.field::<u32>(cstate::OWNER)?;
                    if country != 0 && country != body.field::<u32>(cstate::CONTROLLER)? {
                        let accumulator = self.state_modifiers(pointer, country, links)?;
                        let value =
                            modifier_accumulator::lookup_at(self, accumulator, NETWORK_MODIFIER)?;
                        let network_modifier = operands.effective(value.raw);
                        if network_modifier != 0 {
                            rows.push(StateVisibilityRow {
                                state,
                                country,
                                network_modifier,
                            });
                        }
                    }
                    Ok(())
                },
            )?;
            Ok(TableRows::StateVisibility(rows))
        });
        snapshot.scheduled(TableId::IncomingDiplomaticActions, hour, full, || {
            self.incoming_actions(countries)
        });
        snapshot.scheduled(TableId::Capitulation, hour, full, || {
            self.capitulation(countries, links, registry?)
        });
    }

    fn unit_intel(&self, countries: &[Country]) -> Result<TableRows> {
        let mut rows = Vec::new();
        let mut read_unit = |pointer, expected_class| {
            let (unit, class) = self.unit(pointer)?;
            if class != expected_class {
                return Err("native unit intel roster class mismatch");
            }
            let viewers = self.array(pointer, cunit::VIEWER_DATA, entry::STRIDE)?;
            for ordinal in 0..viewers.count {
                let address = viewers
                    .element(ordinal, entry::STRIDE)
                    .ok_or("invalid native unit viewer entry")?;
                let body = Block::<{ entry::STRIDE }>::read(self, address)?;
                rows.push(UnitIntelRow {
                    unit,
                    ordinal,
                    viewer: body.field(entry::VIEWER)?,
                    level: body.field(entry::LEVEL)?,
                });
            }
            Ok(())
        };
        for country in countries {
            for division in self.pointers(country.pointer, ccountry::DIVISIONS)? {
                read_unit(division, 0)?;
            }
            for fleet in self.pointers(country.pointer, ccountry::FLEETS)? {
                self.check(fleet, naval::FLEET, "native unit intel fleet type mismatch")?;
                for force in self.pointers(fleet, naval::TASK_FORCES)? {
                    read_unit(force, 1)?;
                }
            }
            for gun in self.pointers(country.pointer, ccountry::RAILWAY_UNITS)? {
                read_unit(gun, 13)?;
            }
        }
        Ok(TableRows::UnitIntel(rows))
    }

    pub(in crate::native::game) fn state_modifiers(
        &self,
        state: usize,
        owner: u32,
        links: Array,
    ) -> Result<usize> {
        self.state_modifier_accumulator(state, owner, |id| country_slot(self, links, id))
    }

    fn capitulation(
        &self,
        countries: &[Country],
        links: Array,
        registry: Modifiers,
    ) -> Result<TableRows> {
        let keys = [SURRENDER_LIMIT, FORCED_LIMIT, MAX_LIMIT_OFFSET];
        let operands = [
            registry.operands(self, SURRENDER_LIMIT, b"MODIFIER_SURRENDER_LIMIT")?,
            registry.operands(self, FORCED_LIMIT, b"MODIFIER_FORCED_SURRENDER_LIMIT")?,
            registry.operands(
                self,
                MAX_LIMIT_OFFSET,
                b"MODIFIER_MAX_SURRENDER_LIMIT_OFFSET",
            )?,
        ];
        let mut rows = Vec::with_capacity(countries.len());
        for country in countries {
            let root = self.diplomacy(country.pointer)?;
            let date = root + CAPITULATION_DATE;
            self.check(date, DATE, "native capitulation date mismatch")?;
            self.check(
                date + 16,
                PERSISTENT_DATE,
                "native persistent capitulation date mismatch",
            )?;
            let [limit, forced, offset] =
                self.country_modifiers(country.pointer, keys, operands)?;
            let mut recipients = Vec::new();
            for goal in self.pointers(root, diplomacy::OWNED_WARGOALS)? {
                self.check(goal, WAR_GOAL, "native capitulation war goal type mismatch")?;
                recipients.push(self.field(goal, goals::RECIPIENT)?);
            }
            rows.push(CapitulationRow {
                country: country.id,
                capitulated: self.field(root, CAPITULATED)?,
                capitulated_hour: self.field(date, 8)?,
                cached_held_core_weight: Recorded::Value(Some(
                    self.field(country.pointer, HELD_CORE_WEIGHT)?,
                )),
                cached_total_core_weight: Recorded::Value(Some(
                    self.field(country.pointer, TOTAL_CORE_WEIGHT)?,
                )),
                cached_held_territory_weight: Recorded::Value(Some(
                    self.field(country.pointer, HELD_TERRITORY_WEIGHT)?,
                )),
                cached_total_territory_weight: Recorded::Value(Some(
                    self.field(country.pointer, TOTAL_TERRITORY_WEIGHT)?,
                )),
                war_goal_recipients: Recorded::Value(Some(recipients)),
                surrender_limit_modifier: Recorded::Value(Some(limit)),
                forced_surrender_limit_modifier: Recorded::Value(Some(forced)),
                max_surrender_limit_offset: Recorded::Value(Some(offset)),
                selected_collaboration: Recorded::Value(Some(
                    self.selected_collaboration(country.pointer, links)?,
                )),
                ..CapitulationRow::default()
            });
        }
        Ok(TableRows::Capitulation(rows))
    }

    fn selected_collaboration(&self, country: usize, links: Array) -> Result<i64> {
        let target = self.field::<i32>(country, ccountry::SURRENDER_TARGET)?;
        if target <= 0 {
            return Ok(0);
        }
        let slot = country_slot(self, links, target as u32)?;
        let status = self.pointer(country, COLLABORATION)?;
        self.check(status, STATUS, "native collaboration status type mismatch")?;
        if self.pointer(status, STATUS_OWNER)? != country {
            return Err("native collaboration status owner mismatch");
        }
        let Some(pair) = pdx_robin_hood_table::find(self, status + BY_TARGET, slot)? else {
            return Ok(0);
        };
        self.check(pair.value, PAIR, "native collaboration pair type mismatch")?;
        if country_slot(
            self,
            links,
            self.field(pair.value, collaboration::TARGET_COUNTRY)?,
        )? != slot
        {
            return Err("native collaboration target mismatch");
        }
        self.field(pair.value, collaboration::PROGRESS)
    }

    fn incoming_actions(&self, countries: &[Country]) -> Result<TableRows> {
        let mut rows = Vec::new();
        for country in countries {
            let pointer = self.pointer(country.pointer, INCOMING_QUEUE)?;
            if pointer == 0 {
                continue;
            }
            self.check(pointer, QUEUE, "native incoming action queue type mismatch")?;
            if self.field::<u32>(pointer, queue::OWNER)? != country.id {
                return Err("native incoming action queue owner mismatch");
            }
            for (ordinal, wrapper) in self.slots(pointer, queue::ACTIONS)?.into_iter().enumerate() {
                if wrapper == 0 {
                    continue;
                }
                let handle = self.reference(wrapper, ACTION, incoming::REFERENCE_TYPE)?;
                let body = Block::<{ action::LAST_COMMAND_HOUR + 4 }>::read(
                    self,
                    self.pointer(wrapper, incoming::BODY)?,
                )?;
                rows.push(IncomingDiplomaticActionRow {
                    country: country.id,
                    ordinal: ordinal as u32,
                    handle,
                    status: self.field(wrapper, incoming::STATUS_BYTE)?,
                    action_type: body.field(action::ACTION_TYPE)?,
                    actor: body.field(action::ACTOR)?,
                    original_actor: body.field(action::ORIGINAL_ACTOR)?,
                    recipient: body.field(action::RECIPIENT)?,
                    original_recipient: body.field(action::ORIGINAL_RECIPIENT)?,
                    hour: body.field(action::HOUR)?,
                    last_command_hour: body.field(action::LAST_COMMAND_HOUR)?,
                });
            }
        }
        Ok(TableRows::IncomingDiplomaticActions(rows))
    }
}
