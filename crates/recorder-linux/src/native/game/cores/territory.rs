use super::super::{Block, Game, Result, StateBody};
use engine_native::cprovince::{self, controller_areas};
use engine_sites::Rva;
use replay_data::rows::{ControllerAreaNode, ProvinceRow, Recorded};
use std::collections::HashMap;

const STATE_DATABASE: Rva = Rva(0x454d4a0);
const STATE_DATABASE_TYPE: Rva = Rva(0x43a6de8);
const STATE_TEMPLATE: Rva = Rva(0x43a6d88);
const CONTROLLER_AREA_TYPE: Rva = Rva(0x4424690);
const OWNER_AREA_TYPE: Rva = Rva(0x44246e0);
const CONTINENTS: usize = 0x58;
const TEMPLATE: usize = 0x20;
const CONTINENT: usize = 0x138;
const DEFINITION: usize = 0xd8;
const CONTROLLER_AREA: usize = 0xf0;
const OWNER_AREA: usize = 0xf8;

pub(in crate::native::game) struct Continents(HashMap<usize, u32>);

impl Continents {
    pub(in crate::native::game) fn read(game: &Game) -> Result<Self> {
        let database = game.pointer(game.site(STATE_DATABASE)?, 0)?;
        game.check(
            database,
            STATE_DATABASE_TYPE,
            "native state database type mismatch",
        )?;
        let mut tokens = HashMap::new();
        for (ordinal, pointer) in game.pointers(database, CONTINENTS)?.into_iter().enumerate() {
            let token = if ordinal == 0 {
                0
            } else {
                let body = Block::<0x34>::read(game, pointer)?;
                let token = body.field::<u32>(0x2c)?;
                if body.0[0x28] == 0 || token == 0 || body.field::<u32>(0x30)? != ordinal as u32 {
                    return Err("native continent identity mismatch");
                }
                token
            };
            if tokens.insert(pointer, token).is_some() {
                return Err("duplicate native continent pointer");
            }
        }
        Ok(Self(tokens))
    }

    pub(in crate::native::game) fn token(
        &self,
        game: &Game,
        state: &StateBody,
        id: u32,
    ) -> Result<u32> {
        let template = Block::<{ CONTINENT + 8 }>::read(game, state.pointer(TEMPLATE)?)?;
        if template.pointer(0)? != game.site(STATE_TEMPLATE)?
            || template.field::<u32>(engine_native_parts::cstate_template::ID)? != id
        {
            return Err("native state template identity mismatch");
        }
        self.0
            .get(&template.pointer(CONTINENT)?)
            .copied()
            .ok_or("native state continent outside database")
    }
}

pub(in crate::native::game) fn areas<const N: usize>(
    game: &Game,
    bodies: &[(u32, usize, Block<N>)],
    rows: &mut [ProvinceRow],
) -> Result<()> {
    let mut sources = Vec::with_capacity(bodies.len());
    let mut pointers = Vec::with_capacity(bodies.len());
    let mut owners = std::collections::HashSet::new();
    for &(id, province, ref body) in bodies {
        let owner = body.pointer(OWNER_AREA)?;
        if owner != 0 && owners.insert(owner) {
            game.check(owner, OWNER_AREA_TYPE, "native owner area type mismatch")?;
        }
        sources.push(cprovince::Row {
            id,
            ..Default::default()
        });
        pointers.push(controller_areas::Pointers {
            province,
            definition: body.pointer(DEFINITION)?,
            controller: body.pointer(CONTROLLER_AREA)?,
            owner,
        });
    }
    let mut output = controller_areas::Output::default();
    controller_areas::Store::new().capture_located(
        game,
        Some(game.site(CONTROLLER_AREA_TYPE)?),
        &mut sources,
        &pointers,
        &mut output,
        None,
    )?;
    for (row, source) in rows.iter_mut().zip(sources) {
        row.controller_area = Recorded::Value(source.controller_area);
        row.owner_area = Recorded::Value(source.owner_area);
        row.area_node = Recorded::Value(source.area_node.map(|index| {
            let node = &output.nodes[index as usize];
            ControllerAreaNode {
                first_land: node.first_land,
                neighbours: output.neighbours(node).map(<[u32]>::to_vec),
            }
        }));
    }
    Ok(())
}
