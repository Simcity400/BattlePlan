use super::super::{
    BUILDING, BUILDING_STATUS, BUILDING_TEMPLATE, STATE, STATE_BUILDINGS,
    appearance::CHARACTER,
    buildings,
    cores::words,
    modifiers::{COUNTRY_MODIFIERS, Modifiers},
};
use super::scientists::{
    CHARACTER_SCIENTIST, INJURY_DAYS, MODIFIERS as SCIENTIST_MODIFIERS, SCIENTIST, SKILLS,
};
use super::{
    Array, Country, Game, OWNER, PROVINCE, Program, ProjectScientistAssignment, Result, Rva, pool,
};
use engine_executable::modifier_keys;
use engine_native::{
    cbuilding, ccharacter, cprovince::buildings as status, creference_registry, cscientist,
    modifier_accumulator::lookup_at,
};
use engine_native_parts::scientist_skill_entry as skill;
use engine_projects::program_details as detail;
use replay_data::rows::ProjectFacilityOperand as Operand;

const ONE: i64 = 100_000;
const CONFIGURATION: usize = 0x48;
const SUPPLY: usize = 0xf8;
const BASIC: usize = 0x180;
const SPECIALIZATIONS: usize = 0x270;
const SCOPE: usize = 0x294;
const ENABLED: usize = 0x18;
const ORDINAL: usize = 0x2b8;
const PROVINCE_STATE: usize = 0xe0;
const PROVINCE_BUILDINGS: usize = 0x1b0;
const TRAIT: Rva = Rva(0x435fd98);
const TRAIT_MODIFIERS: usize = 0x50;
const BREAKTHROUGH_KEY: u32 = 0x27b;
const MINIMUM_SUPPLY: (Rva, Rva) = (Rva(0x45b45f8), Rva(0x446a300));
const MINIMUM_RESOURCES: (Rva, Rva) = (Rva(0x45b4678), Rva(0x446a450));
const SKILL_SPEED: Rva = Rva(0x45b4658);
const SKILL_SPEED_REGISTRY: Rva = Rva(0x446a418);
const SKILL_GAIN: (Rva, Rva) = (Rva(0x45b46d8), Rva(0x446a5a0));
const TECHNOLOGY_BONUS: (Rva, Rva) = (Rva(0x45b46e8), Rva(0x446a5d8));
const INJURY: (Rva, Rva) = (Rva(0x45b4718), Rva(0x446a680));
const EXPERIENCE: (Rva, Rva) = (Rva(0x45b4798), Rva(0x446a808));
const SUPPORT: (Rva, Rva) = (Rva(0x45b47b8), Rva(0x446a878));

fn mul(left: i64, right: i64) -> i64 {
    left.wrapping_mul(right) / ONE
}

fn building(game: &Game, configuration: usize, province: usize, state: usize) -> Result<i64> {
    let status = if game.field::<i32>(configuration, SCOPE)? > 0 {
        province + PROVINCE_BUILDINGS
    } else {
        state + STATE_BUILDINGS
    };
    game.check(
        status,
        BUILDING_STATUS,
        "native facility building status type mismatch",
    )?;
    if game.field::<u8>(configuration, ENABLED)? == 0 {
        return Ok(0);
    }
    let indices = game.array(status, status::BUILDING_INDICES, 4)?;
    if indices.count == 0 {
        return Ok(0);
    }
    let ordinal = game.field(configuration, ORDINAL)?;
    let slot = indices
        .element(ordinal, 4)
        .ok_or("native facility building ordinal out of range")?;
    let index = game.field::<i32>(slot, 0)?;
    if index == -1 {
        return Ok(0);
    }
    let buildings = game.array(status, status::BUILDINGS, 8)?;
    let slot = buildings
        .element(index as u32, 8)
        .ok_or("native facility building index out of range")?;
    let pointer = game.pointer(slot, 0)?;
    game.check(pointer, BUILDING, "native facility building type mismatch")?;
    if game.pointer(pointer, buildings::OWNER)? != status
        || game.pointer(pointer, buildings::TEMPLATE)? != configuration
    {
        return Err("native facility building identity mismatch");
    }
    let level = game.field(pointer, cbuilding::LEVEL)?;
    let healthy = game.field(pointer, cbuilding::HEALTHY_LEVEL)?;
    let partial = game.field(pointer, cbuilding::PARTIAL_HEALTH)?;
    Ok(detail::health(level, healthy, partial).clamp(-ONE, ONE))
}

pub(super) fn read(
    game: &Game,
    body: &Program,
    countries: &[Country],
    links: Array,
    provinces: Array,
    active: Option<u32>,
    assignments: &[ProjectScientistAssignment],
) -> Result<Vec<Operand>> {
    let configuration = body.pointer(CONFIGURATION)?;
    game.check(
        configuration,
        BUILDING_TEMPLATE,
        "native facility configuration type mismatch",
    )?;
    let id = body.field(PROVINCE)?;
    let slot = provinces
        .element(id, 8)
        .ok_or("native facility province index out of range")?;
    let province = game.pointer(slot, 0)?;
    if game.province_id(province, provinces)? != id {
        return Err("native facility province identity mismatch");
    }
    let state = game.pointer(province, PROVINCE_STATE)?;
    game.check(state, STATE, "native facility state type mismatch")?;
    let health = building(game, configuration, province, state)?;
    let supply = body.field::<i64>(SUPPLY)?;
    let minimum = game.research_define(MINIMUM_SUPPLY)?;
    let supply = if supply < minimum {
        minimum
    } else {
        supply.min(ONE)
    };
    let basic = body.field::<i64>(BASIC)?;
    let owner = body.field(OWNER)?;
    let slot = links
        .element(owner, 4)
        .ok_or("native facility owner out of range")?;
    let canonical = game.field::<u32>(slot, 0)?;
    let country = countries
        .iter()
        .find(|country| country.canonical_slot == canonical)
        .ok_or("native facility owner missing")?;
    let project = match active {
        Some(token) => pool::active(game, country.pointer, token)?,
        None => None,
    };
    let resources = if let Some(project) = &project {
        let minimum = game.research_define(MINIMUM_RESOURCES)?;
        mul(ONE.wrapping_sub(minimum), project.resource_ratio).wrapping_add(minimum)
    } else {
        ONE
    };
    let mut rows = Vec::new();
    for (kind, raw) in [
        (detail::BUILDING, health),
        (detail::SUPPLY, supply),
        (detail::BASIC, basic),
        (detail::RESOURCES, resources),
    ] {
        rows.push(Operand {
            kind,
            raw,
            ..Default::default()
        });
    }
    let keys = project
        .as_ref()
        .map_or(&[][..], |p| p.speed_keys.as_slice());
    let specializations = if assignments.iter().any(|row| row.scientist != 0) {
        words(game, game.array(configuration, SPECIALIZATIONS, 4)?)?
    } else {
        Vec::new()
    };
    if keys.is_empty() && specializations.is_empty() && project.is_none() {
        return Ok(rows);
    }
    let registry = Modifiers::read(game)?;
    if !keys.is_empty() {
        let state = game.state_modifiers(state, owner, links)?;
        for (ordinal, &key) in keys.iter().enumerate() {
            let operands = registry.registered_operands(game, key)?;
            for (kind, root) in [
                (detail::COUNTRY, country.pointer + COUNTRY_MODIFIERS),
                (detail::STATE, state),
            ] {
                let value = lookup_at(game, root, key)?;
                let raw = operands.effective(value.raw).wrapping_add(ONE);
                rows.push(Operand {
                    kind,
                    raw,
                    key,
                    ordinal: ordinal as u32,
                    ..Default::default()
                });
            }
        }
    }
    let facility = Facility {
        game,
        registry,
        basic,
        keys,
        specializations,
        project: project.as_ref().map(|project| project.specialization),
    };
    for (index, assignment) in assignments.iter().enumerate() {
        facility.scientist(assignment.scientist, index as u32, &mut rows)?;
    }
    Ok(rows)
}

struct Facility<'a> {
    game: &'a Game,
    registry: Modifiers,
    basic: i64,
    keys: &'a [u32],
    specializations: Vec<u32>,
    project: Option<u32>,
}

impl Facility<'_> {
    fn scientist(&self, reference: u64, assignment: u32, rows: &mut Vec<Operand>) -> Result<()> {
        let game = self.game;
        let source = Operand {
            scientist: reference,
            assignment,
            ..Default::default()
        };
        let Some(character) = creference_registry::resolve_linux(game, &game.image, reference)?
        else {
            if let Some(token) = self.project {
                rows.push(Operand {
                    kind: detail::SKILL,
                    token,
                    ..source
                });
            }
            return Ok(());
        };
        if game.reference(character, CHARACTER, ccharacter::REFERENCE_TYPE)? != reference {
            return Err("native facility scientist reference mismatch");
        }
        let scientist = game.pointer(character, CHARACTER_SCIENTIST)?;
        game.check(
            scientist,
            SCIENTIST,
            "native facility scientist type mismatch",
        )?;
        if game.pointer(scientist, 8)? != character {
            return Err("native facility scientist character mismatch");
        }
        let skills = game.array(scientist, SKILLS, skill::STRIDE)?;
        let level = |token: u32| -> Result<i32> {
            for index in 0..skills.count {
                let entry = skills
                    .element(index, skill::STRIDE)
                    .ok_or("native scientist skill index out of range")?;
                if game.field::<u32>(entry, skill::TOKEN)? == token {
                    return game.field(entry, skill::LEVEL);
                }
            }
            Ok(0)
        };
        let fraction = if assignment == 0 {
            ONE
        } else {
            game.research_define(SUPPORT)?
        };
        if let Some(token) = self.project {
            let address = game.site(SKILL_SPEED)?;
            game.check(
                address + 24,
                SKILL_SPEED_REGISTRY,
                "native scientist speed define mismatch",
            )?;
            let speeds = game.array(address, 0, 8)?;
            let slot = speeds
                .element(level(token)? as u32, 8)
                .ok_or("native scientist skill outside speed define")?;
            let bonus = game.field::<i64>(slot, 0)?;
            let raw = if assignment == 0 {
                bonus.wrapping_add(ONE)
            } else {
                mul(fraction, bonus).wrapping_add(ONE).max(ONE)
            };
            rows.push(Operand {
                kind: detail::SKILL,
                token,
                raw,
                ..source
            });
        }
        for (ordinal, &token) in self.specializations.iter().enumerate() {
            let contributions = self.contributions(scientist, level(token)?, fraction)?;
            for (kind, raw) in contributions {
                rows.push(Operand {
                    kind,
                    token,
                    raw,
                    ordinal: ordinal as u32,
                    ..source
                });
            }
        }
        if !self.keys.is_empty() {
            let injury = if game.field::<i32>(scientist, INJURY_DAYS)? > 0 {
                game.research_define(INJURY)?
            } else {
                ONE
            };
            let traits = game.pointers(scientist, cscientist::TRAIT_DATA)?;
            for (ordinal, &key) in self.keys.iter().enumerate() {
                let source = Operand {
                    key,
                    ordinal: ordinal as u32,
                    ..source
                };
                rows.push(Operand {
                    kind: detail::INJURY,
                    raw: injury,
                    ..source
                });
                let operands = self.registry.registered_operands(game, key)?;
                for &pointer in &traits {
                    game.check(
                        pointer,
                        TRAIT,
                        "native facility scientist trait type mismatch",
                    )?;
                    let token = game.field(pointer, cscientist::TRAIT_TOKEN)?;
                    let amount = lookup_at(game, pointer + TRAIT_MODIFIERS, key)?;
                    let raw = mul(fraction, operands.effective(amount.raw)).wrapping_add(ONE);
                    rows.push(Operand {
                        kind: detail::TRAIT,
                        token,
                        raw,
                        ..source
                    });
                }
            }
        }
        Ok(())
    }

    fn contributions(
        &self,
        scientist: usize,
        level: i32,
        fraction: i64,
    ) -> Result<[(u32, i64); 3]> {
        let game = self.game;
        let factor = |key, name: &[u8]| -> Result<i64> {
            let operands = self.registry.operands(game, key, name)?;
            let value = lookup_at(game, scientist + SCIENTIST_MODIFIERS, key)?;
            Ok(operands.effective(value.raw).wrapping_add(ONE))
        };
        let breakthrough = if level > 0 {
            let gain = game.research_define(SKILL_GAIN)? as i32;
            let modifier = factor(
                BREAKTHROUGH_KEY,
                b"MODIFIER_SCIENTIST_BREAKTHROUGH_BONUS_FACTOR",
            )?;
            let base = i64::from(level)
                .wrapping_mul(i64::from(gain))
                .wrapping_mul(self.basic);
            mul(mul(mul(base, ONE), modifier), fraction)
        } else {
            ONE
        };
        let bonus = game.research_define(TECHNOLOGY_BONUS)?;
        let modifier = factor(
            modifier_keys::SCIENTIST_RESEARCH_BONUS_FACTOR,
            b"MODIFIER_SCIENTIST_RESEARCH_BONUS_FACTOR",
        )?;
        let base = mul(i64::from(level).wrapping_mul(ONE), bonus);
        let technology = mul(mul(mul(base, self.basic), modifier), fraction);
        let experience = mul(game.research_define(EXPERIENCE)?, fraction);
        Ok([
            (detail::BREAKTHROUGH, breakthrough),
            (detail::TECHNOLOGY, technology),
            (detail::EXPERIENCE, experience),
        ])
    }
}
