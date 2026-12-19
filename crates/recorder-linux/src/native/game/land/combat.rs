pub(in crate::native::game) mod commander;
mod details;
mod divisions;
pub(in crate::native::game) mod engagements;
mod progress;
pub(in crate::native::game::land) mod results;

use super::{Array, Country, Game, Result, Rva, Snapshot, cgame_state};
use crate::native::game::{PROVINCE, complete};
use engine_native::{
    cland_combat as combat, cland_combatant as side, cnaval_combat as naval,
    cnaval_combatant::SideLayout, creference_registry, cunit,
};
use replay_data::rows::{
    LandCombatRow, NavalCombatParticipantRow, NavalCombatRow, TableId, TableRows,
    UnitCombatReference,
};

pub(in crate::native::game) const LAND: Rva = Rva(0x4427a58);
const MANAGER: Rva = Rva(0x44287b0);
const LAND_BODY: Rva = Rva(0x4427b60);
pub(in crate::native::game) const LAND_SIDE: Rva = Rva(0x4427930);
pub(in crate::native::game) const BORDER: Rva = Rva(0x4424fe0);
const BORDER_BODY: Rva = Rva(0x44250e8);
pub(in crate::native::game) const BORDER_SIDE: Rva = Rva(0x4425150);
pub(in crate::native::game) const NAVAL: Rva = Rva(0x4422308);
const NAVAL_BODY: Rva = Rva(0x4422408);
const NAVAL_SIDE: Rva = Rva(0x4422d18);
const NAVAL_GROUP: Rva = Rva(0x4422ca0);
const NAVAL_MEMBER: Rva = Rva(0x4422a30);
const IS_ATTACKER: usize = side::LINUX_IS_ATTACKER;

struct Battle {
    pointer: usize,
    sides: [usize; 2],
    border: bool,
    row: LandCombatRow,
}

impl Battle {
    fn units(&self, game: &Game, index: usize) -> Result<Vec<usize>> {
        let roster = [&self.row.attackers, &self.row.defenders][index];
        let units = game.pointers(self.sides[index], side::UNITS)?;
        if units.len() != roster.len() {
            return Err("native combat member count changed during capture");
        }
        for (&unit, &division) in units.iter().zip(roster) {
            if game.unit(unit)? != (division, 0) {
                return Err("native land combat division mismatch");
            }
        }
        Ok(units)
    }
}

fn naval_layout(locate: impl Fn(Rva) -> Option<usize>) -> naval::Layout {
    naval::Layout {
        naval: locate(NAVAL),
        land: locate(LAND),
        border: locate(BORDER),
        province: locate(PROVINCE),
        group: locate(NAVAL_GROUP),
        member: locate(NAVAL_MEMBER),
        side: SideLayout {
            vtable: locate(NAVAL_SIDE),
            groups: 0xe0,
            positioning: 0x150,
            anti_air: 0x168,
        },
    }
}

impl Game {
    pub(super) fn naval_combats(&self, state: usize, snapshot: &mut Snapshot) {
        let layout = naval_layout(|site| self.image.at(site));
        let mut battles = Vec::new();
        let mut members = Vec::new();
        let outcome = naval::walk_located(
            self,
            &layout,
            state,
            &mut battles,
            &mut members,
            &mut Vec::new(),
            |_| 0,
        )
        .capture;
        let battles = complete(outcome.combats, battles);
        self.naval_details(
            state,
            &layout,
            battles.as_deref().map_err(|&reason| reason),
            snapshot,
        );
        snapshot.record(
            TableId::NavalCombats,
            battles.map(|mut rows| {
                rows.sort_unstable_by_key(|row| row.id);
                TableRows::NavalCombats(
                    rows.into_iter()
                        .map(|row| NavalCombatRow {
                            id: row.id,
                            province: row.province,
                            attacker_positioning: row.attacker_positioning,
                            defender_positioning: row.defender_positioning,
                            attacker_anti_air: row.attacker_anti_air,
                            defender_anti_air: row.defender_anti_air,
                            registry_ordinal: row.registry_ordinal,
                        })
                        .collect(),
                )
            }),
        );
        snapshot.record(
            TableId::NavalCombatParticipants,
            complete(outcome.participants, members).map(|mut rows| {
                rows.sort_unstable_by_key(|row| row.key());
                TableRows::NavalCombatParticipants(
                    rows.into_iter()
                        .map(|row| NavalCombatParticipantRow {
                            combat: row.combat,
                            side: row.side,
                            battle_slot: row.battle_slot,
                            ship: row.ship,
                            owner: row.owner,
                            state: row.state,
                        })
                        .collect(),
                )
            }),
        );
    }

    fn participants(
        &self,
        battle: usize,
        class: Rva,
        attacker: bool,
    ) -> Result<(Vec<u64>, Vec<u32>)> {
        let offset = if attacker {
            combat::ATTACKER
        } else {
            combat::DEFENDER
        };
        let side = self.pointer(battle, offset)?;
        self.check(side, class, "native battle side type mismatch")?;
        if self.pointer(side, side::COMBAT)? != battle
            || self.field::<u8>(side, IS_ATTACKER)? != u8::from(attacker)
        {
            return Err("native battle side identity mismatch");
        }
        let mut units = Vec::new();
        let mut classes = Vec::new();
        for pointer in self.pointers(side, side::UNITS)? {
            let (handle, class) = self.unit(pointer)?;
            units.push(handle);
            classes.push(class);
        }
        Ok((units, classes))
    }

    pub(in crate::native::game) fn battle(
        &self,
        battle: usize,
    ) -> Result<(UnitCombatReference, Rva)> {
        let class = self.pointer(battle, 0)?;
        let (body, side, kind) = if class == self.site(LAND)? {
            (LAND_BODY, LAND_SIDE, cunit::COMBAT_LAND)
        } else if class == self.site(BORDER)? {
            (BORDER_BODY, BORDER_SIDE, cunit::COMBAT_BORDER_WAR)
        } else if class == self.site(NAVAL)? {
            (NAVAL_BODY, NAVAL_SIDE, cunit::COMBAT_NAVAL)
        } else {
            return Err("unknown native battle class");
        };
        self.check(
            battle + combat::BODY,
            body,
            "native battle body type mismatch",
        )?;
        let id: u64 = self.field(battle, combat::HANDLE)?;
        if id >> 32 == 0 || (body == LAND_BODY && id as u32 != combat::TYPE_WORD) {
            return Err("native battle handle mismatch");
        }
        Ok((UnitCombatReference { combat: id, kind }, side))
    }

    pub(in crate::native::game) fn unit_battle(
        &self,
        pointer: usize,
        owner: u32,
        links: Array,
        provinces: Array,
    ) -> Result<(UnitCombatReference, u8, u32)> {
        let (entry, class) = self.battle(pointer)?;
        if creference_registry::resolve_linux(self, &self.image, entry.combat)?
            != Some(pointer + combat::BODY)
        {
            return Err("native unit combat registry identity mismatch");
        }
        let side = self.pointer(pointer, combat::ATTACKER)?;
        self.check(side, class, "native unit combat attacker type mismatch")?;
        if self.pointer(side, side::COMBAT)? != pointer || self.field::<u8>(side, IS_ATTACKER)? != 1
        {
            return Err("native unit combat attacker identity mismatch");
        }
        let membership = side::membership(self, side, owner, links.count, |tag| {
            let slot = self.field::<u32>(
                links
                    .element(tag, 4)
                    .ok_or("native combat country link missing")?,
                0,
            )?;
            (slot != 0)
                .then_some(slot)
                .ok_or("native combat country slot missing")
        })?;
        let province = self.province_id(self.pointer(pointer, combat::PROVINCE)?, provinces)?;
        Ok((
            entry,
            if membership.contains_country() { 1 } else { 2 },
            province,
        ))
    }

    fn land_combats(&self, state: usize, provinces: Array) -> Result<Vec<Battle>> {
        let mut rows = Vec::new();
        for battle in self.pointers(state, cgame_state::COMBATS + 8)? {
            let class = self.pointer(battle, 0)?;
            if class == self.site(NAVAL)? {
                continue;
            }
            let (entry, side) = self.battle(battle)?;
            let (attackers, attacker_classes) = self.participants(battle, side, true)?;
            let (defenders, defender_classes) = self.participants(battle, side, false)?;
            let row = LandCombatRow {
                id: entry.combat,
                province: self.province_id(self.pointer(battle, combat::PROVINCE)?, provinces)?,
                day: self.field(battle, combat::DAY)?,
                duration: self.field(battle, combat::DURATION)?,
                attackers,
                defenders,
                attacker_classes,
                defender_classes,
            };
            rows.push(Battle {
                pointer: battle,
                border: entry.kind == cunit::COMBAT_BORDER_WAR,
                sides: [
                    self.pointer(battle, combat::ATTACKER)?,
                    self.pointer(battle, combat::DEFENDER)?,
                ],
                row,
            });
        }
        rows.sort_unstable_by_key(|battle| battle.row.id);
        Ok(rows)
    }

    pub(super) fn land_battles(
        &self,
        state: usize,
        provinces: Array,
        countries: &[Country],
        snapshot: &mut Snapshot,
    ) {
        let battles = self.land_combats(state, provinces);
        let sources = battles.as_deref().map_err(|&reason| reason);
        snapshot.record(
            TableId::CombatLogObservers,
            sources.and_then(|battles| {
                self.combat_log_observers(
                    battles.iter().map(|battle| (battle.row.id, battle.sides)),
                )
                .map(TableRows::CombatLogObservers)
            }),
        );
        snapshot.record(
            TableId::LandCombatProgress,
            sources.and_then(|battles| progress::losses(self, battles)),
        );
        snapshot.record(
            TableId::LandCombatSides,
            sources.and_then(|battles| progress::sides(self, state, battles)),
        );
        snapshot.record(
            TableId::LandCombatModifiers,
            sources.and_then(|battles| progress::modifiers(self, battles)),
        );
        let mut reserves = divisions::Reserves::default();
        let divisions = sources.and_then(|battles| {
            divisions::capture(self, state, provinces, countries, battles, &mut reserves)
        });
        snapshot.record(
            TableId::ReserveModifierTrees,
            divisions
                .as_ref()
                .map(|_| reserves.trees(self))
                .map_err(|&reason| reason),
        );
        snapshot.record(
            TableId::LandCombatDivisionModifiers,
            sources
                .and_then(|battles| progress::division_modifiers(self, battles, divisions.is_ok())),
        );
        snapshot.record(
            TableId::LandCombatDetails,
            sources.and_then(|battles| details::capture(self, state, battles)),
        );
        snapshot.record(
            TableId::LandCombatDivisions,
            divisions.map(TableRows::LandCombatDivisions),
        );
        snapshot.record(
            TableId::LandCombats,
            battles.map(|rows| {
                TableRows::LandCombats(rows.into_iter().map(|battle| battle.row).collect())
            }),
        );
    }
}
