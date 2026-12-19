use super::super::cores::words;
use super::{
    ActiveSlot, Block, DATABASE_INDEX, Game, HANDLE, ResearchAppliedBonusRow as Bonus,
    ResearchStatus, Result, TEMPLATE, modifiers::Rows,
};
use engine_research::{climited_use_tech_bonus as speed, climited_use_tech_cost_reduction as cost};
use engine_sites::Rva;
use replay_data::rows::ResearchModifierRow as Row;

const SPEED_GRANT: Rva = Rva(0x43bc600);
const COST_GRANT: Rva = Rva(0x43bc678);
const CATEGORY_TOKEN: usize = 0x2c;

pub(super) struct Grant {
    pointer: usize,
    occurrence: u32,
    uses: i32,
    claims: i32,
    value: Bonus,
}

pub(super) fn read(game: &Game, status: &ResearchStatus) -> Result<Vec<Grant>> {
    let mut grants = Vec::new();
    for pointer in game.read_slots(status.speed_grants?)? {
        let body = Block::<{ speed::SPEED_BONUS + 8 }>::read(game, pointer)?;
        if body.pointer(0)? != game.site(SPEED_GRANT)? {
            return Err("native research speed grant type mismatch");
        }
        grants.push(Grant {
            pointer,
            occurrence: grants.len() as u32,
            uses: body.field(speed::USES)?,
            claims: body.field(speed::CLAIMS)?,
            value: Bonus {
                resolved: 1,
                id: body.field(speed::ID)?,
                name: body.text(game, pointer, speed::NAME)?,
                ahead_reduction_raw: body.field(speed::AHEAD_REDUCTION)?,
                speed_bonus_raw: body.field(speed::SPEED_BONUS)?,
                ..Default::default()
            },
        });
    }
    for (ordinal, pointer) in game
        .read_slots(status.cost_grants?)?
        .into_iter()
        .enumerate()
    {
        let body = Block::<{ cost::ID + 4 }>::read(game, pointer)?;
        if body.pointer(0)? != game.site(COST_GRANT)? {
            return Err("native research cost grant type mismatch");
        }
        grants.push(Grant {
            pointer,
            occurrence: ordinal as u32,
            uses: body.field(cost::USES)?,
            claims: 0,
            value: Bonus {
                resolved: 1,
                id: body.field(cost::ID)?,
                name: body.text(game, pointer, cost::NAME)?,
                cost_reduction_raw: Some(body.field(cost::REDUCTION)?),
                ..Default::default()
            },
        });
    }
    Ok(grants)
}

pub(super) fn applied(
    game: &Game,
    country: u32,
    active: &[ActiveSlot],
    inventory: Result<&[Grant]>,
) -> Result<Vec<Bonus>> {
    let mut rows = Vec::new();
    for slot in active {
        let ids = game.array(slot.pointer, super::APPLIED_BONUS_IDS, 4)?;
        if ids.count != slot.bonus_count {
            return Err("native applied research bonus count changed");
        }
        for (ordinal, id) in words(game, ids)?.into_iter().enumerate() {
            // The game searches speed grants before cost reductions. Consumed grants
            // can disappear while their ID still belongs to the active technology.
            let id = id as i32;
            let mut matches = inventory?.iter().filter(|grant| grant.value.id == id);
            let value = if let Some(grant) = matches.next() {
                if matches.any(|other| {
                    other.value.cost_reduction_raw.is_some()
                        == grant.value.cost_reduction_raw.is_some()
                }) {
                    return Err("duplicate native research grant ID");
                }
                grant.value.clone()
            } else {
                Bonus {
                    id,
                    ..Default::default()
                }
            };
            rows.push(Bonus {
                country,
                index: slot.index,
                technology_handle: slot.handle,
                ordinal: ordinal as u32,
                ..value
            });
        }
    }
    Ok(rows)
}

pub(super) fn inventory(
    game: &Game,
    next_grant: i32,
    grants: &[Grant],
    rows: &mut Rows,
) -> Result<()> {
    rows.start(
        engine_research::research_modifiers::grants::INVENTORY_INDEX,
        0,
    );
    rows.value(Row::GRANT_COUNTER, i64::from(next_grant))?;
    for grant in grants {
        let value = &grant.value;
        let id = value.id as u32;
        let cost = value.cost_reduction_raw.is_some();
        let (kind, technologies, categories) = if cost {
            (Row::COST_GRANT, cost::TECHNOLOGIES, cost::CATEGORIES)
        } else {
            (Row::SPEED_GRANT, speed::TECHNOLOGIES, speed::CATEGORIES)
        };
        rows.push(
            kind,
            value.cost_reduction_raw.unwrap_or(value.speed_bonus_raw),
            value.ahead_reduction_raw,
            grant.occurrence,
            id,
            value.name.clone(),
        )?;
        rows.push(
            Row::GRANT_USES,
            i64::from(grant.uses),
            i64::from(grant.claims),
            u32::from(cost),
            id,
            Vec::new(),
        )?;
        for template in game.pointers(grant.pointer, technologies)? {
            game.check(
                template,
                TEMPLATE,
                "native research grant technology type mismatch",
            )?;
            let token = game.field::<u32>(template, HANDLE)?;
            let index = game.field::<i32>(template, DATABASE_INDEX)?;
            rows.push(
                Row::GRANT_TECHNOLOGY,
                i64::from(token),
                i64::from(index),
                u32::from(cost),
                id,
                Vec::new(),
            )?;
        }
        for category in game.pointers(grant.pointer, categories)? {
            let token = game.field::<u32>(category, CATEGORY_TOKEN)?;
            rows.push(
                Row::GRANT_CATEGORY,
                i64::from(token),
                0,
                u32::from(cost),
                id,
                Vec::new(),
            )?;
        }
    }
    Ok(())
}
