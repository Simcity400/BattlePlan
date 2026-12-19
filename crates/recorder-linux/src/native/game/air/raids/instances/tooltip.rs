mod names;
mod target;
mod wing;

use super::{
    AIR_WING, Array, Block, Game, Instance, Result, SHIP, SOURCE, TARGET, TableRows, UNIT,
    cequipment_type, raid, source,
};
use crate::native::game::{air, land::subunit_stat, naval};
use engine_native::{
    carmy, cgame_state, cprovince, creference_registry, cship, cstrategic_air,
    csub_unit_definition as subunit, cunit,
};
use engine_native_air::raid_tooltip_operands::*;
use engine_sites::Rva;
use replay_data::rows::RaidTooltipOperandRow;

const SUBUNITS: Rva = Rva(0x454db38);
const SUBUNIT_DATABASE: Rva = Rva(0x448ab10);
const NULL_SUBUNIT: Rva = Rva(0x448ac30);
const SUBUNIT_IS_REAL: usize = 0xc;
const RECON_STAT: usize = 0x06;
const MAX_STRENGTH_STAT: usize = 0x3d;

#[derive(Default)]
struct Operands {
    rows: Vec<RaidTooltipOperandRow>,
    raid: u64,
    start: usize,
}

impl Operands {
    fn begin(&mut self, raid: u64) {
        self.raid = raid;
        self.start = self.rows.len();
    }

    fn push(&mut self, kind: u32, key: u32, raw: i64) -> Result<()> {
        let ordinal = u32::try_from(self.rows.len() - self.start)
            .map_err(|_| "native raid tooltip ordinal overflow")?;
        self.rows.push(RaidTooltipOperandRow {
            raid: self.raid,
            ordinal,
            kind,
            key,
            raw,
        });
        Ok(())
    }
}

struct Tooltip<'a> {
    game: &'a Game,
    state: usize,
    links: Array,
}

impl Game {
    pub(super) fn raid_tooltips(
        &self,
        instances: &[Instance],
        state: usize,
        links: Array,
    ) -> Result<TableRows> {
        let mut out = Operands::default();
        self.raid_requirements(&mut out)?;
        let tooltip = Tooltip {
            game: self,
            state,
            links,
        };
        for instance in instances {
            let raid = &instance.raid;
            if raid.phase == raid::PHASE_ENDED {
                continue;
            }
            out.begin(u64::from(raid.id) << 32 | u64::from(raid.reference_type));
            if tooltip.capture(instance, &mut out).is_err() {
                // The replay treats a refused raid as one indivisible witness.
                out.rows.truncate(out.start);
                out.push(UNREADABLE, 0, 0)?;
            }
        }
        out.rows.sort_unstable_by_key(|row| (row.raid, row.ordinal));
        Ok(TableRows::RaidTooltipOperands(out.rows))
    }

    fn raid_requirements(&self, out: &mut Operands) -> Result<()> {
        let db = self.pointer(self.site(SUBUNITS)?, 0)?;
        self.check(
            db,
            SUBUNIT_DATABASE,
            "native raid subunit database mismatch",
        )?;
        for (index, pointer) in self
            .pointers(db, subunit::DATABASE_VECTOR)?
            .into_iter()
            .enumerate()
        {
            let body = Block::<{ SUBUNIT_IS_REAL + 1 }>::read(self, pointer)?;
            let expected = if index == 0 {
                NULL_SUBUNIT
            } else {
                air::SUBUNIT
            };
            if body.pointer(0)? != self.site(expected)? {
                return Err("native raid subunit type mismatch");
            }
            let token = if index == 0 {
                0
            } else {
                body.field(subunit::TOKEN)?
            };
            out.push(
                SUBUNIT_ACTIVE,
                token,
                i64::from(body.field::<u8>(SUBUNIT_IS_REAL)?),
            )?;
        }
        for pointer in self.raid_types()? {
            out.begin(definition_key(self.raid_type(pointer)?));
            for (essential, kind) in [(true, ESSENTIAL_ORDER), (false, ADDITIONAL_ORDER)] {
                let entries = self.raid_equipment_order(pointer, essential)?;
                out.push(kind, 0, entries.len() as i64)?;
                for (equipment, _) in entries {
                    let token = self.field(equipment, cequipment_type::TOKEN)?;
                    if token == 0 {
                        return Err("native raid requirement type missing");
                    }
                    out.push(kind, token, 0)?;
                }
            }
        }
        Ok(())
    }
}

impl Tooltip<'_> {
    fn capture(&self, instance: &Instance, out: &mut Operands) -> Result<()> {
        let army_ref: u64 = instance.body.field(UNIT)?;
        let wing_ref: u64 = instance.body.field(AIR_WING)?;
        out.push(REFERENCES, 0, army_ref as i64)?;
        out.push(REFERENCES, 1, wing_ref as i64)?;
        let province = self.target(instance, out)?;
        let army = self.game.raid_unit(army_ref)?;
        let wing = self.game.resolve_wing(wing_ref)?;
        self.unit_names(army, wing, out)?;
        self.source(instance, out)?;
        if let Some(army) = army {
            self.army(army, out)?;
        }
        if let Some(wing) = wing {
            self.wing(wing, province, out)?;
        }
        Ok(())
    }

    fn army(&self, army: usize, out: &mut Operands) -> Result<()> {
        let game = self.game;
        for (key, offset) in [
            (ARMY_STRENGTH, carmy::STRENGTH),
            (ARMY_ORGANISATION, carmy::ORGANISATION),
            (ARMY_EXPERIENCE, carmy::EXPERIENCE),
        ] {
            out.push(ARMY, key, game.field(army, offset)?)?;
        }
        let stats = game.pointer(army, cunit::STAT_BLOCK)?;
        out.push(
            ARMY_STATS,
            ARMY_STATS_RECON,
            game.field(stats, subunit_stat(RECON_STAT))?,
        )?;
        out.push(
            ARMY_STATS,
            ARMY_STATS_MAX_STRENGTH,
            game.field(stats, subunit_stat(MAX_STRENGTH_STAT))?,
        )?;
        let roster = game.array(army, carmy::MANPOWER_DATA, 8)?;
        for index in 0..roster.count {
            let at = roster
                .element(index, 8)
                .ok_or("native raid manpower outside roster")?;
            out.push(MANPOWER, index, i64::from(game.field::<i32>(at, 4)?))?;
        }
        Ok(())
    }

    fn manager(&self) -> Result<usize> {
        let manager = self.game.pointer(self.state, air::AIR_MANAGER)?;
        self.game
            .check(manager, air::MANAGER, "native raid air manager mismatch")?;
        Ok(manager)
    }

    fn owner(&self, country: u32) -> Result<Option<usize>> {
        let game = self.game;
        let slot = game.air_slot(self.links, country)?;
        if slot == 0 {
            return Ok(None);
        }
        let owners = game.array(self.manager()?, air::COUNTRY_LIST, 8)?;
        let entry = owners
            .element(slot, 8)
            .ok_or("native raid air owner outside roster")?;
        let owner = game.pointer(entry, 0)?;
        if owner == 0 {
            return Ok(None);
        }
        game.check(
            owner,
            air::COUNTRY_AIR,
            "native raid air owner type mismatch",
        )?;
        if game.air_slot(self.links, game.field(owner, cstrategic_air::COUNTRY)?)? != slot {
            return Err("native raid air owner identity mismatch");
        }
        Ok(Some(owner))
    }

    fn region(&self, pointer: usize) -> Result<Option<u32>> {
        let regions = self
            .game
            .array(self.state, cgame_state::STRATEGIC_REGIONS, 8)?;
        self.game.mission_region(pointer, regions)
    }

    fn ship(&self, handle: u64) -> Result<Option<usize>> {
        let game = self.game;
        let Some(ship) = creference_registry::resolve_linux(game, &game.image, handle)? else {
            return Ok(None);
        };
        if game.reference(ship, naval::SHIP, cship::HANDLE_TYPE)? != handle {
            return Err("native raid carrier identity mismatch");
        }
        Ok(Some(ship))
    }
}
