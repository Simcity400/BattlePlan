use super::super::{Block, Game, Result, land::combat, ordered};
use engine_native::{cland_combat, cland_combatant, corders_group, creference_registry};
use replay_data::rows::{BorderConflictRow, TableRows};

const STATE_TREE: usize = 0x858;
const PROVINCE_TREE: usize = 0xb0;
const NODE_VALUE: usize = 0x20;
const COUNTRY: usize = 0x4b8;
const GROUP: usize = 0x4e0;

fn sides(game: &Game, battle: usize, border_only: bool) -> Result<[usize; 2]> {
    let class = game.pointer(battle, 0)?;
    let expected = if class == game.site(combat::BORDER)? {
        combat::BORDER_SIDE
    } else if !border_only && class == game.site(combat::LAND)? {
        combat::LAND_SIDE
    } else {
        return Err("native border combat identity mismatch");
    };
    let sides = [
        game.pointer(battle, cland_combat::ATTACKER)?,
        game.pointer(battle, cland_combat::DEFENDER)?,
    ];
    for side in sides {
        game.check(side, expected, "native border combat side type mismatch")?;
        if game.pointer(side, cland_combatant::COMBAT)? != battle {
            return Err("native border combat side backlink mismatch");
        }
    }
    Ok(sides)
}

pub(in crate::native::game) fn conflict_countries(
    game: &Game,
    state: usize,
) -> Result<Vec<[i32; 2]>> {
    let tree = state + STATE_TREE;
    let header = Block::<40>::read(game, tree)?;
    let mut countries = Vec::new();
    ordered::walk::<40, _>(game, tree, &header.0, |_, _, node| {
        let [attacker, defender] = sides(game, node.pointer(NODE_VALUE)?, true)?;
        countries.push([
            game.field(attacker, COUNTRY)?,
            game.field(defender, COUNTRY)?,
        ]);
        Ok(())
    })?;
    Ok(countries)
}

pub(in crate::native::game) fn conflict_groups<const N: usize>(
    game: &Game,
    bodies: &[(u32, usize, Block<N>)],
) -> Result<TableRows> {
    let mut rows = Vec::new();
    for &(province, pointer, ref body) in bodies {
        let mut groups = Vec::new();
        let header = &body.0[PROVINCE_TREE..];
        ordered::walk::<40, _>(game, pointer + PROVINCE_TREE, header, |_, _, node| {
            let [attacker, defender] = sides(game, node.pointer(NODE_VALUE)?, false)?;
            for side in [defender, attacker] {
                let reference = game.field::<u64>(side, GROUP)?;
                if reference as u32 != corders_group::REFERENCE_TYPE {
                    continue;
                }
                let Some(group) = creference_registry::resolve_linux(game, &game.image, reference)?
                else {
                    continue;
                };
                let handle = game.orders_group(group)?;
                if handle != reference {
                    return Err("native border combat group handle mismatch");
                }
                if game.field::<u64>(group, corders_group::BORDER_WAR)? != 0
                    && !groups.contains(&handle)
                {
                    groups.push(handle);
                }
            }
            Ok(())
        })?;
        if body.field::<u64>(PROVINCE_TREE + 32)? != 0 {
            rows.push(BorderConflictRow { province, groups });
        }
    }
    Ok(TableRows::BorderConflicts(rows))
}
