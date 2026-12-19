mod designs;

use super::{
    Array, Block, EQUIPMENT_TYPE, Game, Result, Rva, Snapshot, TableId, TableRows, entries, status,
};
use crate::native::game::{
    air::{SUBUNIT, SUBUNIT_INDEX},
    read_blocks,
};
use designs::Designs;
use engine_deployment::{cdeployment_status as deployment, unit_bonuses as bonus};
use engine_native::{cequipment_type, cequipment_variant, csub_unit_definition as definition};
use replay_data::rows::{
    CountryLocalSubunitRow, CountryUnitBonusRow, LocalSubunitRequirement, UnitBonusGrant,
    UnitBonusStat, UnitBonusTarget,
};

const DATABASE: Rva = Rva(0x454db38);
const DATABASE_TYPE: Rva = Rva(0x448ab10);
const REQUIREMENTS: Rva = Rva(0x43a4bd8);
const BONUS: Rva = Rva(0x43eb0a8);
const STAT_BONUS: Rva = Rva(0x43eb030);
const CATEGORY: Rva = Rva(0x448a930);
const REAL: usize = 0xc;
const COMBAT_WIDTH: usize = 0x50;
const GRANTS: usize = 0x80;
const STATS: usize = 0x98;
const DESIGN_COST: usize = 0x5e0;
type Unit = Block<{ DESIGN_COST + 4 }>;
type Requirements = Vec<[u8; definition::ARCHETYPE_REQUIREMENT_STRIDE]>;

struct Units {
    bodies: Vec<Unit>,
    requirements: Vec<Requirements>,
}

impl Units {
    fn read(game: &Game, pointers: &[usize]) -> Result<Self> {
        let mut bodies = Vec::with_capacity(pointers.len());
        read_blocks(game.pid, pointers, |_, _, body: Unit| {
            if body.pointer(0)? != game.site(SUBUNIT)?
                || body.field::<u32>(definition::TOKEN)? == 0
                || body.0[REAL] != 1
            {
                return Err("native subunit identity mismatch");
            }
            if body.pointer(definition::ARCHETYPE_REQUIREMENTS)? != game.site(REQUIREMENTS)? {
                return Err("native subunit requirements type mismatch");
            }
            bodies.push(body);
            Ok(())
        })?;
        if bodies.len() != pointers.len() {
            return Err("missing native subunit definition");
        }
        let requirements = vectors(game, &bodies, definition::ARCHETYPE_REQUIREMENTS_DATA)?;
        Ok(Self {
            bodies,
            requirements,
        })
    }
}

fn vectors<const N: usize>(
    game: &Game,
    bodies: &[Unit],
    offset: usize,
) -> Result<Vec<Vec<[u8; N]>>> {
    let mut rows = vec![Vec::new(); bodies.len()];
    let mut addresses = Vec::new();
    let mut owners = Vec::new();
    let mut gather = |addresses: &[usize], owners: &[usize]| {
        read_blocks(game.pid, addresses, |entry, _, item: Block<N>| {
            rows[owners[entry]].push(item.0);
            Ok(())
        })
    };
    for (ordinal, body) in bodies.iter().enumerate() {
        let array =
            Array::from_header(body.field(offset)?, N).ok_or("invalid native subunit vector")?;
        for index in 0..array.count {
            addresses.push(
                array
                    .element(index, N)
                    .ok_or("invalid native subunit vector index")?,
            );
            owners.push(ordinal);
            if addresses.len() == libc::UIO_MAXIOV as usize {
                gather(&addresses, &owners)?;
                addresses.clear();
                owners.clear();
            }
        }
    }
    gather(&addresses, &owners)?;
    Ok(rows)
}

impl Game {
    pub(super) fn subunits(
        &self,
        sources: &[(u32, usize)],
        hour: i32,
        full: bool,
        snapshot: &mut Snapshot,
    ) {
        let managers = sources
            .iter()
            .map(|&(country, production)| {
                Ok((
                    country,
                    self.deployment_manager(self.pointer(production, status::COUNTRY)?)?,
                ))
            })
            .collect::<Result<Vec<_>>>();
        snapshot.scheduled(TableId::CountryUnitBonuses, hour, full, || {
            self.unit_bonuses(managers.as_ref().map_err(|&reason| reason)?)
        });
        let mut designs = Designs::new(hour, full);
        let locals = managers.and_then(|managers| self.local_subunits(&managers, &mut designs));
        let complete = locals.as_ref().map(|_| ()).map_err(|&reason| reason);
        snapshot.record(TableId::CountryLocalSubunits, locals);
        snapshot.scheduled(TableId::SubunitDesigns, hour, full, || {
            complete?;
            designs.publish()
        });
    }

    fn local_subunits(
        &self,
        managers: &[(u32, usize)],
        designs: &mut Designs,
    ) -> Result<TableRows> {
        let database = self.pointer(self.site(DATABASE)?, 0)?;
        self.check(
            database,
            DATABASE_TYPE,
            "native subunit database type mismatch",
        )?;
        let globals = self.slots(database, definition::DATABASE_VECTOR)?;
        let baseline = Units::read(
            self,
            globals.get(1..).ok_or("empty native subunit database")?,
        )?;
        designs.capture(self, 0, &baseline);
        let mut rows = Vec::new();
        for &(country, manager) in managers {
            let clones = self.pointers(manager, deployment::LOCAL_SUBUNITS)?;
            let local = Units::read(self, &clones)?;
            designs.capture(self, country, &local);
            for ((pointer, body), own) in clones
                .into_iter()
                .zip(&local.bodies)
                .zip(local.requirements)
            {
                let token = body.field::<u32>(definition::TOKEN)?;
                let index = body.field::<u32>(SUBUNIT_INDEX)? as usize;
                let &global = globals
                    .get(index)
                    .ok_or("native local subunit outside database")?;
                if index == 0
                    || pointer == global
                    || baseline.bodies[index - 1].field::<u32>(definition::TOKEN)? != token
                {
                    return Err("native local subunit differs from its database entry");
                }
                if own == baseline.requirements[index - 1] {
                    continue;
                }
                let mut requirements = Vec::with_capacity(own.len());
                for bytes in own {
                    let entry = Block(bytes);
                    let archetype = Block::<{ REAL + 1 }>::read(self, entry.pointer(0)?)?;
                    let archetype_token = archetype.field(cequipment_type::TOKEN)?;
                    if archetype.pointer(0)? != self.site(EQUIPMENT_TYPE)?
                        || archetype.0[REAL] == 0
                        || archetype_token == 0
                    {
                        return Err("native local subunit archetype unavailable");
                    }
                    requirements.push(LocalSubunitRequirement {
                        archetype_token,
                        amount_raw: entry.field(8)?,
                    });
                }
                rows.push(CountryLocalSubunitRow {
                    country,
                    token,
                    requirements,
                });
            }
        }
        rows.sort_unstable_by_key(|row| (row.country, row.token));
        if rows
            .windows(2)
            .any(|p| (p[0].country, p[0].token) == (p[1].country, p[1].token))
        {
            return Err("duplicate native local subunit");
        }
        Ok(TableRows::CountryLocalSubunits(rows))
    }

    fn unit_bonuses(&self, managers: &[(u32, usize)]) -> Result<TableRows> {
        if engine_sites::stat_count() != cequipment_variant::MAX_STAT_COUNT {
            return Err("native subunit stat layout unavailable");
        }
        let mut rows = Vec::new();
        for &(country, manager) in managers {
            let list = self.array(manager, deployment::UNIT_BONUSES, bonus::STRIDE)?;
            for ordinal in 0..list.count {
                let pointer = list
                    .element(ordinal, bonus::STRIDE)
                    .ok_or("invalid native unit bonus")?;
                let body = Block::<{ bonus::STRIDE }>::read(self, pointer)?;
                let kind = body.field::<u32>(bonus::SOURCE_KIND)?;
                if body.pointer(0)? != self.site(BONUS)?
                    || body.pointer(bonus::PAYLOAD)? != self.site(STAT_BONUS)?
                    || kind >= bonus::SOURCE_KINDS
                {
                    return Err("native unit bonus type or source mismatch");
                }
                let mut targets = Vec::new();
                let payload = pointer + bonus::PAYLOAD;
                for exact in self.pointers(payload, bonus::EXACT_TARGETS)? {
                    targets.push(self.bonus_target(exact, None)?);
                }
                let categories = self.array(
                    payload,
                    bonus::CATEGORY_TARGETS,
                    bonus::CATEGORY_TARGET_STRIDE,
                )?;
                targets.extend(entries::<{ bonus::CATEGORY_TARGET_STRIDE }, _>(
                    self,
                    categories,
                    |pair| {
                        let token = self.bonus_category(pair.pointer(0)?)?;
                        self.bonus_target(pair.pointer(bonus::CATEGORY_TARGET_BONUS)?, Some(token))
                    },
                )?);
                rows.push(CountryUnitBonusRow {
                    country,
                    ordinal,
                    source_kind: kind as u8,
                    source_id: body.field(bonus::SOURCE_ID)?,
                    source_number: body.field(bonus::SOURCE_NUMBER)?,
                    label: body.text(self, pointer, bonus::LABEL)?,
                    targets,
                });
            }
        }
        Ok(TableRows::CountryUnitBonuses(rows))
    }

    fn bonus_category(&self, pointer: usize) -> Result<u32> {
        self.check(pointer, CATEGORY, "native unit bonus category mismatch")?;
        let token = self.field(pointer, bonus::CATEGORY_TOKEN)?;
        if token == 0 {
            return Err("missing native unit bonus category token");
        }
        Ok(token)
    }

    fn bonus_target(&self, pointer: usize, category: Option<u32>) -> Result<UnitBonusTarget> {
        let body =
            Block::<{ STATS + cequipment_variant::MAX_STAT_COUNT * 8 }>::read(self, pointer)?;
        let token = category.unwrap_or(body.field(definition::TOKEN)?);
        if body.pointer(0)? != self.site(SUBUNIT)? || token == 0 {
            return Err("native unit bonus target mismatch");
        }
        let mut stats = Vec::new();
        for selector in 0..engine_sites::stat_count() {
            let value_raw = body.field(STATS + engine_sites::native_stat_index(selector) * 8)?;
            if value_raw != 0 {
                stats.push(UnitBonusStat {
                    selector: selector as u32,
                    value_raw,
                });
            }
        }
        Ok(UnitBonusTarget {
            category: category.is_some(),
            token,
            combat_width_raw: body.field(COMBAT_WIDTH)?,
            stats,
            grants: self.subunit_grants(body.field(GRANTS)?)?,
        })
    }

    fn subunit_grants(&self, header: [u8; 16]) -> Result<Vec<UnitBonusGrant>> {
        let grants = Array::from_header(header, bonus::BATTALION_GRANT_STRIDE)
            .ok_or("invalid native unit bonus grants")?;
        entries::<{ bonus::BATTALION_GRANT_STRIDE }, _>(self, grants, |grant| {
            let entries_header =
                Array::from_header(grant.field(bonus::GRANT_STATS)?, bonus::GRANT_STAT_STRIDE)
                    .ok_or("invalid native unit bonus grant stats")?;
            let stats = entries::<{ bonus::GRANT_STAT_STRIDE }, _>(self, entries_header, |stat| {
                let native = stat.field::<u32>(0)? as usize;
                if native >= engine_sites::stat_count() {
                    return Err("native grant selector outside stat block");
                }
                Ok(UnitBonusStat {
                    selector: engine_sites::stat_index(native) as u32,
                    value_raw: stat.field(bonus::GRANT_STAT_AMOUNT)?,
                })
            })?;
            Ok(UnitBonusGrant {
                category_token: self.bonus_category(grant.pointer(bonus::GRANT_CATEGORY)?)?,
                add: grant.field(bonus::GRANT_ADD)?,
                display_as_percentage: grant.field(bonus::GRANT_DISPLAY_AS_PERCENTAGE)?,
                stats,
            })
        })
    }
}
