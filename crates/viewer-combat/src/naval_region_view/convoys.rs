use super::{Content, Element, enemies, links, text};
use crate::binding::Bindings;
use replay_data::rows::{ConvoyClientRow, ResourceOriginRow, TradeRouteRow, tables};
use replay_frame::frame::DecodedFrame;
use std::collections::{BTreeMap, HashMap};
use viewer_runtime::count_math;
use viewer_foundation::perspective::Vision;

const CONVOY_SALT: u32 = 0xab5;
const SUPPLY_TRANSFER: u8 = 1;
const IMPORT: u8 = 2;
const LEND_LEASE: u8 = 4;
const MARKET: u8 = 6;
const NAVAL_ROUTE: u8 = 2;

type RouteKey = (u8, u32, u32);

struct Clients<'a> {
    links: BTreeMap<u32, u32>,
    clients: &'a [ConvoyClientRow],
    origins: &'a [ResourceOriginRow],
    routes: HashMap<RouteKey, &'a TradeRouteRow>,
}

impl<'a> Clients<'a> {
    fn read(frame: &'a DecodedFrame) -> Result<Self, String> {
        Ok(Self {
            links: links(frame)?,
            clients: frame.complete::<tables::ConvoyClients>().map_err(|e| e.to_string())?,
            origins: frame.complete::<tables::ResourceOrigins>().map_err(|e| e.to_string())?,
            routes: frame
                .complete::<tables::TradeRoutes>()
                .map_err(|e| e.to_string())?
                .iter()
                .map(|row| ((row.class, row.country, row.other), row))
                .collect(),
        })
    }

    fn slot(&self, raw: u32) -> Option<u32> {
        self.links.get(&raw).copied()
    }

    fn count(&self, slot: u32, region: u32) -> Result<i32, String> {
        let ours = |raw| self.slot(raw) == Some(slot);
        let clients = self
            .clients
            .iter()
            .filter(|row| match row.category {
                IMPORT | SUPPLY_TRANSFER => ours(row.owner),
                LEND_LEASE | MARKET => ours(row.other),
                _ => false,
            })
            .map(|row| (row.convoys_assigned, (row.route_class, row.route_country, row.route_other)));
        let origins = self
            .origins
            .iter()
            .filter(|row| row.list == 0 && ours(row.country))
            .map(|row| (row.convoys_assigned, (0, row.country, row.state)));
        let mut sum = 0_i32;
        for (convoys, key) in clients.chain(origins) {
            if convoys != 0 && crosses(self.routes.get(&key).copied(), key, region)? {
                sum = sum.wrapping_add(convoys);
            }
        }
        Ok(sum)
    }
}

fn crosses(route: Option<&TradeRouteRow>, key: RouteKey, region: u32) -> Result<bool, String> {
    let route = route.ok_or_else(|| format!("the route {key:?} of a convoy client has no TradeRoutes row"))?;
    match route.kind {
        NAVAL_ROUTE if route.path.is_empty() && (route.from == 0 || route.to == 0) => {
            Err("a naval route without both ports carries convoys, and its sea regions are not recorded".into())
        }
        NAVAL_ROUTE => Ok(route.path.contains(&region)),
        _ => Ok(false),
    }
}

fn enemy_convoys(content: &Content, frame: &DecodedFrame, vision: &Vision, clients: &Clients, region: u32) -> Result<[i32; 2], String> {
    let [cap, ..] = content.assets.naval_region_ship_intel.clone()?;
    let law = content.assets.naval_region_convoy_intel.clone()?;
    let mut sum = [0_i32; 2];
    for raw in enemies(frame, vision)? {
        let slot = if raw == 0 { 0 } else { clients.slot(raw).ok_or_else(|| format!("enemy {raw} has no CountryLinks row"))? };
        let count = clients.count(slot, region)?;
        let ratio = super::counts::intel(frame, vision, &clients.links, slot, cap)?;
        let [low, high] = count_math::count_range_seeded(count, ratio, CONVOY_SALT, frame.hour, law);
        sum = [sum[0].wrapping_add(low), sum[1].wrapping_add(high)];
    }
    Ok(sum)
}

pub(super) fn bind(content: &Content, frame: &DecodedFrame, vision: &Vision, root: &Element, out: &mut Bindings, region: u32) {
    let clients = Clients::read(frame);
    let own = clients.as_ref().map_err(Clone::clone).and_then(|clients| clients.count(vision.ours(), region));
    text(out, root, "convoys_text", own.map(|count| count.to_string()).map_err(|why| format!("naval region view convoys: {why}")));
    let enemy = clients
        .as_ref()
        .map_err(Clone::clone)
        .and_then(|clients| enemy_convoys(content, frame, vision, clients, region))
        .map(super::counts::range_text);
    text(out, root, "enemy_convoys_text", enemy.map_err(|why| format!("naval region view enemy convoys: {why}")));
}
