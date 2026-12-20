use super::{Array, Block, Game, ROUTE, Result, Trade, cgame_state, clients::Client, map};
use engine_native::cstrategic_navy as navy;
use replay_data::rows::{RegionalConvoyEfficiencyRow, ResourceOriginRow, TableRows, TradeRouteRow};
use std::collections::{BTreeMap, BTreeSet, HashMap};

#[derive(Default)]
struct Route {
    address: usize,
    market: bool,
    affected: BTreeSet<u32>,
}

pub(super) struct Routes {
    pub(super) rows: Vec<TradeRouteRow>,
    affected: BTreeSet<(u32, u32)>,
}

struct Map<'a> {
    game: &'a Game,
    regions: Array,
    states: HashMap<usize, u32>,
    provinces: Array,
}

impl Map<'_> {
    fn state(&self, pointer: usize) -> Result<u32> {
        self.states
            .get(&pointer)
            .copied()
            .ok_or("native trade route state outside map")
    }

    fn read(
        &self,
        route: &Route,
        (country, class, other): (u32, u8, u32),
    ) -> Result<TradeRouteRow> {
        let game = self.game;
        let body = Block::<{ map::ROUTE_SEA_REGIONS + 16 }>::read(game, route.address)?;
        if body.pointer(0)? != game.site(ROUTE)? {
            return Err("native trade route type mismatch");
        }
        let kind = body.field(map::ROUTE_KIND)?;
        let mut row = TradeRouteRow {
            country,
            class,
            other,
            kind,
            ..Default::default()
        };
        if route.market {
            let state = |offset| match body.pointer(offset)? {
                0 => Ok(None),
                pointer => self.state(pointer).map(Some),
            };
            row.source_state = state(map::ROUTE_FROM)?;
            row.destination_state = state(map::ROUTE_TO)?;
        }
        let naval = kind == map::NAVAL;
        let (from, to, list) = if naval {
            (
                map::ROUTE_FROM_PORT,
                map::ROUTE_TO_PORT,
                map::ROUTE_SEA_REGIONS,
            )
        } else {
            (map::ROUTE_FROM, map::ROUTE_TO, map::ROUTE_LAND_STATES)
        };
        let from = body.pointer(from)?;
        let to = body.pointer(to)?;
        let path =
            Array::from_header(body.field(list)?, 8).ok_or("invalid native trade route path")?;
        if from == 0 || to == 0 || path.count == 0 {
            return Ok(row);
        }
        let end = |pointer| {
            if naval {
                game.province_id(pointer, self.provinces)
            } else {
                self.state(pointer)
            }
        };
        row.from = end(from)?;
        row.to = end(to)?;
        for pointer in game.read_slots(path)? {
            let id = if naval {
                game.mission_region(pointer, self.regions)?
                    .ok_or("missing native convoy region")?
            } else {
                self.state(pointer)?
            };
            row.path.push(id);
        }
        Ok(row)
    }
}

impl Trade<'_> {
    pub(super) fn routes(
        &self,
        origins: &[(usize, ResourceOriginRow)],
        clients: &[Client],
    ) -> Result<Routes> {
        let mut routes = BTreeMap::new();
        for (address, origin) in origins {
            let mut route = Route {
                address: *address,
                ..Default::default()
            };
            if origin.bad {
                route.affected.insert(origin.country);
            }
            routes.insert(
                (origin.country, map::ORIGIN_ROUTE_CLASS, origin.state),
                route,
            );
        }
        for client in clients {
            let row = &client.row;
            let key = (row.route_country, row.route_class, row.route_other);
            let route = routes.entry(key).or_insert_with(|| Route {
                address: client.route,
                ..Default::default()
            });
            if route.address != client.route {
                return Err("native trade route key names different routes");
            }
            route.market |= row.category == map::MARKET;
            if row.bad {
                route
                    .affected
                    .extend([row.owner, row.other].into_iter().filter(|&id| id != 0));
            }
        }
        let map = Map {
            game: self.game,
            regions: self
                .game
                .array(self.state, cgame_state::STRATEGIC_REGIONS, 8)?,
            states: self
                .states?
                .iter()
                .map(|state| (state.pointer, state.id))
                .collect(),
            provinces: self.game.array(self.state, cgame_state::PROVINCES, 8)?,
        };
        let mut rows = Vec::with_capacity(routes.len());
        let mut affected = BTreeSet::new();
        for (key, route) in routes {
            let row = map.read(&route, key)?;
            if row.kind == map::NAVAL {
                for country in route.affected {
                    affected.extend(row.path.iter().map(|&region| (country, region)));
                }
            }
            rows.push(row);
        }
        Ok(Routes { rows, affected })
    }

    pub(super) fn regional(&self, routes: &Routes) -> Result<TableRows> {
        let mut rows = Vec::with_capacity(routes.affected.len());
        if !routes.affected.is_empty() {
            let navies = self.game.navy_roster(self.state, self.countries)?;
            let mut records = HashMap::new();
            for (country, body) in navies {
                let header = body.field(navy::REGIONAL_CONVOYS)?;
                let array = Array::from_header(header, navy::REGIONAL_CONVOYS_STRIDE)
                    .ok_or("invalid native regional convoy table")?;
                records.insert(country.id, array);
            }
            for &(country, region) in &routes.affected {
                let records = *records
                    .get(&country)
                    .ok_or("native convoy owner missing from navy roster")?;
                rows.push(RegionalConvoyEfficiencyRow {
                    country,
                    region,
                    efficiency: navy::regional_convoy_efficiency(self.game, records, region)?,
                });
            }
        }
        Ok(TableRows::RegionalConvoyEfficiency(rows))
    }
}
