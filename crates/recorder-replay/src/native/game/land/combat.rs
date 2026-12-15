use super::{Array, Game, Result, Rva, Snapshot, cgame_state};
use crate::native::game::{PROVINCE, complete};
use engine_native::{
    cland_combat as combat, cland_combatant as side, cnaval_combat as naval, cnaval_combatant::SideLayout,
};
use replay_data::rows::{
    LandCombatRow, NavalCombatParticipantRow, NavalCombatRow, TableId, TableRows, UnitCombatReference,
};

const LAND: Rva = Rva(0x4427a58);
const LAND_BODY: Rva = Rva(0x4427b60);
const LAND_SIDE: Rva = Rva(0x4427930);
const BORDER: Rva = Rva(0x4424fe0);
const BORDER_BODY: Rva = Rva(0x44250e8);
const BORDER_SIDE: Rva = Rva(0x4425150);
const NAVAL: Rva = Rva(0x4422308);
const NAVAL_SIDE: Rva = Rva(0x4422d18);
const NAVAL_GROUP: Rva = Rva(0x4422ca0);
const NAVAL_MEMBER: Rva = Rva(0x4422a30);
const IS_ATTACKER: usize = 0xd0;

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

#[test]
fn recorder_oracle_native_naval_sides_follow_opposing_groups_and_refuse_stale_members() {
    use engine_native_memory::{memory::SliceMemory, walk::Outcome};
    let mut data = vec![0; 0x4000];
    let put = |data: &mut [u8], at: usize, value: u64| data[at..at + 8].copy_from_slice(&value.to_le_bytes());
    let array = |data: &mut [u8], at: usize, list: u64, count: u64| {
        put(data, at, list);
        put(data, at + 8, count | (count << 32));
    };
    array(&mut data, 0x1268, 0x1500, 2);
    put(&mut data, 0x1500, 0x1600);
    put(&mut data, 0x1600, LAND.0 as u64);
    put(&mut data, 0x1508, 0x1700);
    put(&mut data, 0x1700, NAVAL.0 as u64);
    put(&mut data, 0x1718, 0x1_0000_1269);
    put(&mut data, 0x1728, 0x2000);
    put(&mut data, 0x1730, 0x2400);
    put(&mut data, 0x1738, 0x1900);
    array(&mut data, 0x12b0, 0x1800, 2);
    put(&mut data, 0x1808, 0x1900);
    put(&mut data, 0x1900, PROVINCE.0 as u64);
    put(&mut data, 0x19a4, 1);
    for (side, group) in [(0x2000, 0x2800), (0x2400, 0x2c00)] {
        put(&mut data, side, NAVAL_SIDE.0 as u64);
        put(&mut data, side + 0x18, 0x1700);
        put(&mut data, group, NAVAL_GROUP.0 as u64);
        put(&mut data, group + 0x38, side as u64);
    }
    put(&mut data, 0x2150, 135);
    put(&mut data, 0x2568, 228);
    array(&mut data, 0x20e0, 0x2700, 1);
    put(&mut data, 0x2700, 0x2800);
    put(&mut data, 0x2820, 0x2c00);
    array(&mut data, 0x2c08, 0x2d00, 1);
    put(&mut data, 0x2d00, 0x3000);
    put(&mut data, 0x3000, NAVAL_MEMBER.0 as u64);
    put(&mut data, 0x3008, 0x2_0000_0033);
    put(&mut data, 0x3020, 29);
    put(&mut data, 0x30e8, 0x2c00);
    put(&mut data, 0x3120, 7);
    let layout = naval_layout(|site| Some(site.0));
    let read = |bytes: &[u8]| {
        let memory = SliceMemory { base: 0, bytes };
        let mut battles = Vec::new();
        let mut members = Vec::new();
        let result = naval::walk_located(
            &memory,
            &layout,
            0x1000,
            &mut battles,
            &mut members,
            &mut Vec::new(),
            |_| 0,
        );
        assert_eq!(result.capture.combats, Outcome::Rows { len: 1 });
        assert_eq!(battles[0].registry_ordinal, 1);
        assert_eq!(
            (battles[0].attacker_positioning, battles[0].defender_anti_air),
            (135, 228)
        );
        complete(result.capture.participants, members)
    };
    let rows = read(&data).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!((rows[0].side, rows[0].battle_slot, rows[0].owner), (1, 7, 29));
    put(&mut data, 0x30e8, 0x2800);
    assert!(read(&data).is_err());
}

impl Game {
    pub(super) fn naval_combats(&self, state: usize, snapshot: &mut Snapshot) {
        let layout = naval_layout(|site| self.image.at(site));
        let mut battles = Vec::new();
        let mut members = Vec::new();
        let outcome =
            naval::walk_located(self, &layout, state, &mut battles, &mut members, &mut Vec::new(), |_| 0).capture;
        snapshot.record(
            TableId::NavalCombats,
            complete(outcome.combats, battles).map(|mut rows| {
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

    fn participants(&self, battle: usize, class: Rva, attacker: bool) -> Result<(Vec<u64>, Vec<u32>)> {
        let offset = if attacker { combat::ATTACKER } else { combat::DEFENDER };
        let side = self.pointer(battle, offset)?;
        self.check(side, class, "native battle side type mismatch")?;
        if self.pointer(side, side::COMBAT)? != battle || self.field::<u8>(side, IS_ATTACKER)? != u8::from(attacker) {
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

    fn battle(&self, battle: usize) -> Result<(UnitCombatReference, Rva)> {
        let class = self.pointer(battle, 0)?;
        let (body, side, kind) = if class == self.site(LAND)? {
            (LAND_BODY, LAND_SIDE, engine_native::cunit::COMBAT_LAND)
        } else if class == self.site(BORDER)? {
            (BORDER_BODY, BORDER_SIDE, engine_native::cunit::COMBAT_BORDER_WAR)
        } else {
            return Err("unknown native land battle class");
        };
        self.check(battle + combat::BODY, body, "native battle body type mismatch")?;
        let id: u64 = self.field(battle, combat::HANDLE)?;
        if id >> 32 == 0 || (body == LAND_BODY && id as u32 != combat::TYPE_WORD) {
            return Err("native land battle handle mismatch");
        }
        Ok((UnitCombatReference { combat: id, kind }, side))
    }

    pub(super) fn division_battle(
        &self,
        pointer: usize,
        owner: u32,
        links: Array,
        provinces: Array,
    ) -> Result<(UnitCombatReference, u8, u32)> {
        let (entry, class) = self.battle(pointer)?;
        let side = self.pointer(pointer, combat::ATTACKER)?;
        self.check(side, class, "native division combat attacker type mismatch")?;
        if self.pointer(side, side::COMBAT)? != pointer || self.field::<u8>(side, IS_ATTACKER)? != 1 {
            return Err("native division combat attacker identity mismatch");
        }
        let membership = side::membership(self, side, owner, links.count, |tag| {
            let slot = self.field::<u32>(links.element(tag, 4).ok_or("native combat country link missing")?, 0)?;
            (slot != 0).then_some(slot).ok_or("native combat country slot missing")
        })?;
        let province = self.province_id(self.pointer(pointer, combat::PROVINCE)?, provinces)?;
        Ok((entry, if membership.contains_country() { 1 } else { 2 }, province))
    }

    pub(super) fn land_combats(&self, state: usize, provinces: Array) -> Result<Vec<LandCombatRow>> {
        let mut rows = Vec::new();
        for battle in self.pointers(state, cgame_state::COMBATS + 8)? {
            let class = self.pointer(battle, 0)?;
            if class == self.site(NAVAL)? {
                continue;
            }
            let (entry, side) = self.battle(battle)?;
            let (attackers, attacker_classes) = self.participants(battle, side, true)?;
            let (defenders, defender_classes) = self.participants(battle, side, false)?;
            rows.push(LandCombatRow {
                id: entry.combat,
                province: self.province_id(self.pointer(battle, combat::PROVINCE)?, provinces)?,
                day: self.field(battle, combat::DAY)?,
                duration: self.field(battle, combat::DURATION)?,
                attackers,
                defenders,
                attacker_classes,
                defender_classes,
            });
        }
        rows.sort_unstable_by_key(|row| row.id);
        Ok(rows)
    }
}
