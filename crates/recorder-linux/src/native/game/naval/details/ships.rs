use super::super::{ORGANISATION, SHIP, STRENGTH, models};
use super::{
    Battle, Block, FEX_MEMBER, Game, NavalCombatDetailsRow, Result, Rva, Trees, combat, group,
    weapons::Weapons,
};
use crate::native::game::equipment::entries;
use engine_native::{cfex_member as member, creference_registry};
use replay_data::rows::{NavalCombatDamage, NavalCombatLastTarget, NavalCombatShipRow};
use std::collections::{HashMap, HashSet};

const DAMAGE: Rva = Rva(0x4422b88);
const TARGET: Rva = Rva(0x4422ae0);
const CONVOY: Rva = Rva(0x4422760);
const LAST_TARGET: usize = 0x138;
const AIR_HITS: usize = 0x150;
const NAVAL_HITS: usize = 0x180;
const SHIP_SPEED: usize = 0x220;
pub(super) const BASE_ORGANISATION: usize = 0x2f8;
pub(super) const MAXIMUM_HIT_POINTS: usize = 0x300;
const CONVOY_SPEED: usize = 0x208;
const CONVOY_ORGANISATION: usize = 0x2e0;
const CONVOY_HIT_POINTS: usize = 0x2e8;
const ESCAPING: u32 = 8;

type Key = (u64, u8, u32);
type Member = Block<{ member::RECEIVED_DAMAGE + 48 }>;

pub(super) fn carriers(details: &[NavalCombatDetailsRow]) -> HashSet<Key> {
    let mut slots = HashSet::new();
    for combat in details {
        for (side, row) in combat.sides.iter().enumerate() {
            for plane in &row.planes {
                if plane.source == 0
                    && plane.group_index != u32::MAX
                    && plane.variant != 0
                    && plane.carrier_state & 4 == 0
                    && plane.carrier_member_present != 0
                    && plane.carrier_slot >= 0
                {
                    slots.insert((combat.combat, side as u8, plane.carrier_slot as u32));
                }
            }
        }
    }
    slots
}

fn key(row: &NavalCombatShipRow) -> Key {
    (row.combat, row.side, row.battle_slot)
}

impl Game {
    pub(super) fn naval_ships(
        &self,
        state: usize,
        layout: &combat::Layout,
        battles: &[Battle],
        carriers: &mut HashSet<Key>,
        trees: &mut Trees,
    ) -> Result<Vec<NavalCombatShipRow>> {
        let mut rows = Vec::new();
        if battles.is_empty() {
            return Ok(rows);
        }
        let mut weapons = Weapons::new(self, state, trees)?;
        for battle in battles {
            for (side, &owner) in battle.sides.iter().enumerate() {
                let mut ordinals = HashMap::new();
                for (index, pointer) in self
                    .pointers(owner, layout.side.groups)?
                    .into_iter()
                    .enumerate()
                {
                    if ordinals.insert(pointer, index as u32).is_some() {
                        return Err("duplicate native naval forward group");
                    }
                }
                for &group in &battle.groups[side] {
                    let group_index = ordinals.get(&group).copied().unwrap_or(u32::MAX);
                    for (source, offset) in [(0, group::MEMBERS), (1, 0x70)] {
                        for (index, pointer) in
                            self.pointers(group, offset)?.into_iter().enumerate()
                        {
                            let mut row = self.naval_member(pointer, group)?;
                            row.combat = battle.id;
                            row.side = side as u8;
                            row.member_source = source;
                            row.group_index = group_index;
                            row.member_index = index as u32;
                            let carrier = carriers.remove(&key(&row));
                            let escaping = row.state == ESCAPING;
                            if let Some(ship) =
                                creference_registry::resolve_linux(self, &self.image, row.ship)?
                            {
                                let body = models::Ship::read(self, ship)?;
                                if body.pointer(0)? != self.site(SHIP)?
                                    || body.field::<u64>(8)? != row.ship
                                {
                                    return Err("native naval combat ship identity mismatch");
                                }
                                row.live_ship = 1;
                                if escaping {
                                    row.escape_speed_base = body.field(SHIP_SPEED)?;
                                }
                                row.strength = body.field(STRENGTH)?;
                                row.organisation = body.field(ORGANISATION)?;
                                row.base_organisation = body.field(BASE_ORGANISATION)?;
                                row.maximum_hit_points = body.field(MAXIMUM_HIT_POINTS)?;
                                row.formation_flags = body.field(models::FORMATION_FLAGS)?;
                                row.weapon_context =
                                    weapons.read(ship, &body, owner, escaping || carrier)?;
                            } else if let Some(convoy) =
                                creference_registry::resolve_linux(self, &self.image, row.convoy)?
                            {
                                self.live_convoy(convoy, &mut row)?;
                            }
                            rows.push(row);
                        }
                    }
                }
            }
        }
        rows.sort_unstable_by_key(key);
        if rows.windows(2).any(|pair| key(&pair[0]) == key(&pair[1])) {
            return Err("duplicate native naval battle slot");
        }
        Ok(rows)
    }

    fn naval_member(&self, pointer: usize, group: usize) -> Result<NavalCombatShipRow> {
        let body = Member::read(self, pointer)?;
        if body.pointer(0)? != self.site(FEX_MEMBER)? || body.pointer(member::GROUP)? != group {
            return Err("native naval battle member identity mismatch");
        }
        let present = body.field(LAST_TARGET + 0x10)?;
        let last_target = if present == 0 {
            NavalCombatLastTarget::default()
        } else {
            if body.pointer(LAST_TARGET)? != self.site(TARGET)? {
                return Err("native naval last target type mismatch");
            }
            NavalCombatLastTarget {
                present,
                is_convoy: body.field(LAST_TARGET + 8)?,
                target_group_member_count: body.field(LAST_TARGET + 0xc)?,
            }
        };
        let damage = self.array(pointer, member::DAMAGE_ENTRIES, 0x20)?;
        let damage_entries = entries::<0x20, _>(self, damage, |item| {
            if item.pointer(0)? != self.site(DAMAGE)? {
                return Err("native naval damage entry type mismatch");
            }
            Ok(NavalCombatDamage {
                source: item.field(8)?,
                country: item.field(0x10)?,
                damage: item.field(0x18)?,
            })
        })?;
        let mut received_damage = [0; 6];
        for (index, value) in received_damage.iter_mut().enumerate() {
            *value = body.field(member::RECEIVED_DAMAGE + index * 8)?;
        }
        Ok(NavalCombatShipRow {
            battle_slot: body.field(member::BATTLE_SLOT)?,
            ship: body.field(member::SHIP_HANDLE)?,
            owner: body.field(member::OWNER)?,
            state: body.field(member::STATE)?,
            convoy: body.field(member::CONVOY_HANDLE)?,
            subunit_index: body.field(0x24)?,
            formation_type: body.field(0x28)?,
            build_cost_ic: body.field(member::BUILD_COST_IC)?,
            cached_strength_ratio: body.field(member::CACHED_STRENGTH)?,
            pride: body.field(0x40)?,
            is_convoy: body.field(0x41)?,
            name: body.text(self, pointer, 0x48)?,
            type_name: body.text(self, pointer, 0x68)?,
            sprite: body.text(self, pointer, 0x88)?,
            sunk_by: body.text(self, pointer, member::ATTRIBUTION_NAME)?,
            variant: body.field(0xc8)?,
            arrival_hours: body.field(member::ARRIVAL_HOURS)?,
            received_criticals: body.field(member::RECEIVED_CRITICALS)?,
            evacuation_state: body.field(member::EVACUATION_STATE)?,
            detection_state: body.field(member::DETECTION_STATE)?,
            escape_progress: body.field(member::ESCAPE_PROGRESS)?,
            last_target,
            received_damage,
            damage_entries,
            air_hits: self.naval_air_hits(pointer, AIR_HITS)?,
            naval_hits: self.naval_hits(pointer, NAVAL_HITS)?,
            ..Default::default()
        })
    }

    fn live_convoy(&self, pointer: usize, row: &mut NavalCombatShipRow) -> Result<()> {
        let body = Block::<0x30>::read(self, pointer)?;
        if body.pointer(0)? != self.site(CONVOY)? || body.field::<u64>(8)? != row.convoy {
            return Err("native live convoy identity mismatch");
        }
        let design = body.pointer(0x18)?;
        self.variant(design)?;
        row.live_convoy = 1;
        if row.state == ESCAPING {
            row.escape_speed_base = self.field(design, CONVOY_SPEED)?;
        }
        row.strength = body.field(0x20)?;
        row.organisation = body.field(0x28)?;
        row.base_organisation = self.field(design, CONVOY_ORGANISATION)?;
        row.maximum_hit_points = self.field(design, CONVOY_HIT_POINTS)?;
        Ok(())
    }
}
