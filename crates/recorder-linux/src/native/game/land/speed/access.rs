use super::{
    Array, Block, CONTROLLER, CONTROLLER_AREA, Context, Country, Demand, Game, HashMap, Result,
    STATE, STATE_ID, TableRows, ccountry::MovementHash, cgame_state,
};
use crate::native::game::cores::STATE_PROVINCES;
use engine_native::{carmy, ccountry_supply_system, cunit};
use engine_native_parts::ccontroller_area;
use engine_sites::Rva;
use replay_data::rows::CoreSupplyAccessRow;

const CAPITAL: usize = 0xff0;
const AREA: Rva = Rva(0x4424690);
const MEMBERS: usize = 0xb0;
const NAVY_MANAGER: Rva = Rva(0x44896b8);
const STRATEGIC_NAVY: usize = 0x688;
const NAVAL_ANCHORS: usize = 0x20;
const SUPPLY_ANCHORS: usize = 0x18;

fn hash(game: &Game, address: usize, wide: bool) -> Result<MovementHash> {
    let body = Block::<17>::read(game, address)?;
    MovementHash::from_header(
        body.pointer(0)?,
        body.field(12)?,
        usize::from(body.0[16]),
        wide,
    )
}

impl Game {
    pub(in crate::native::game) fn division_supply_access(
        &self,
        state: usize,
        army: usize,
        owner: Country,
    ) -> Result<bool> {
        let header = Block::<{ cunit::LOCATION + 8 }>::read(self, army)?;
        if carmy::linux_noncore_supply_bypass(&header.0)? != 0 {
            return Ok(true);
        }
        let provinces = self.array(state, cgame_state::PROVINCES, 8)?;
        let location = header.pointer(cunit::LOCATION)?;
        self.province_id(location, provinces)?;
        let area = self.pointer(location, CONTROLLER_AREA)?;
        let links = self.array(state, cgame_state::COUNTRY_LINKS, 4)?;
        let countries = [owner];
        let context = Context::new(self, state, &countries, links)?;
        let capital = context.capital_area(owner, provinces)?;
        context.supply_access(owner, area, capital, provinces)
    }
}

impl Context<'_> {
    pub(super) fn capital_area(&self, owner: Country, provinces: Array) -> Result<usize> {
        let game = self.game;
        let capital = game.field::<i32>(owner.pointer, CAPITAL)?;
        if capital == 0 {
            return Ok(0);
        }
        let id = u32::try_from(capital).map_err(|_| "negative native capital state")?;
        let states = game.array(self.state, cgame_state::STATES, 8)?;
        let slot = states
            .element(id, 8)
            .ok_or("native capital state missing")?;
        let state = game.pointer(slot, 0)?;
        game.check(state, STATE, "native capital state type mismatch")?;
        if game.field::<u32>(state, STATE_ID)? != id {
            return Err("native capital state identity mismatch");
        }
        let mut largest = 0;
        let mut best = 0;
        for province in game.pointers(state, STATE_PROVINCES)? {
            game.province_id(province, provinces)?;
            let controller = game.field::<u32>(province, CONTROLLER)?;
            let slot = self
                .slots
                .get(controller as usize)
                .ok_or("native capital controller unlinked")?;
            if *slot != owner.canonical_slot {
                continue;
            }
            let area = game.pointer(province, CONTROLLER_AREA)?;
            if area == 0 {
                continue;
            }
            game.check(area, AREA, "native capital controller area type mismatch")?;
            let size = game.field::<i32>(area, ccontroller_area::PROVINCE_COUNT)?;
            if size < 0 {
                return Err("negative native controller area size");
            }
            if size > largest {
                largest = size;
                best = area;
            }
        }
        Ok(best)
    }

    pub(super) fn supply_access(
        &self,
        owner: Country,
        area: usize,
        capital: usize,
        provinces: Array,
    ) -> Result<bool> {
        if area == capital {
            return Ok(true);
        }
        if area == 0 {
            return Ok(false);
        }
        let game = self.game;
        game.check(area, AREA, "native controller area type mismatch")?;
        let members = game.pointers(area, MEMBERS)?;
        if members.is_empty() {
            return Ok(false);
        }
        let manager = game.pointer(self.state, STRATEGIC_NAVY)?;
        game.check(
            manager,
            NAVY_MANAGER,
            "native strategic navy manager mismatch",
        )?;
        let anchors = hash(game, manager + NAVAL_ANCHORS, true)?;
        let mut companion = None;
        for province in members {
            let id = game.province_id(province, provinces)?;
            if anchors.lookup(game, id)?.is_none_or(|value| value == 0) {
                continue;
            }
            let ports = *companion.get_or_insert_with(|| {
                let root = game.supply_root(self.state)?;
                let systems = game.supply_systems(self.state, root, &[owner])?;
                let (_, system) = systems
                    .first()
                    .ok_or("native movement supply system absent")?;
                let pointer = system.pointer(ccountry_supply_system::COMPANION)?;
                hash(game, pointer + SUPPLY_ANCHORS, false)
            });
            if ports?.lookup(game, id)?.is_some_and(|value| value >= 0) {
                return Ok(true);
            }
        }
        Ok(false)
    }

    pub(super) fn access(&self, demand: &Demand, provinces: Array) -> TableRows {
        let mut capitals = HashMap::new();
        let mut areas = HashMap::new();
        let mut rows = Vec::with_capacity(demand.areas.len());
        for (&(owner, province), &area) in &demand.areas {
            let access = *areas.entry((owner, area)).or_insert_with(|| {
                let country = self.country(owner)?;
                let capital = *capitals
                    .entry(owner)
                    .or_insert_with(|| self.capital_area(country, provinces));
                self.supply_access(country, area, capital?, provinces)
            });
            rows.push(CoreSupplyAccessRow {
                owner,
                province,
                access: access.ok(),
            });
        }
        TableRows::CoreSupplyAccess(rows)
    }
}
