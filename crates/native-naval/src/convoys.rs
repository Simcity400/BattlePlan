use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use dataset::definitions::Definitions;
use dataset::fold::{self, Dataset, Fold, Hour, In, Input, Seed, Stored};
use dataset::level::RECORDED;
use dataset::rows::{Population, count, reason};
use dataset::stream::{Dark, Reading};
use dataset::stream_out::SeriesOut;
use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, Facts, Instance, Names, Shape, Shown, State};
use replay_data::rows::TableId;
use widget_core::model::{Cell, Column, RowKey};
use widget_core::{Bound, Fixed, Format, Text, TextValue, Value};

pub const COL_VIEWER: &str = "viewer";
pub const COL_REGION: &str = "region";
pub const COL_NAME: &str = "name";
pub const COL_EFFICIENCY: &str = "efficiency";

pub const SCALE: i64 = 100_000;
pub const PERCENT_DECIMALS: u8 = 3;
pub const TRAFFIC_UNKNOWN_REGION: u32 = u32::MAX;
pub const WORLD_TRAFFIC_UNKNOWN_KEY: u64 = (u32::MAX as u64) << 32;

const SUPPLY_TRANSFER: u8 = 1;
const IMPORT: u8 = 2;
const LEND_LEASE: u8 = 4;
const MARKET: u8 = 6;
const NO_ROUTE: u8 = 0;
const NAVAL_ROUTE: u8 = 2;

pub const ABSENT: &str = "No convoy traffic crossed this sea region for this country at this hour";
pub const NEGATIVE_EFFICIENCY: &str = "Recorded regional convoy efficiency is negative";
pub const UNSCALED: &str = "The recorded convoy efficiency does not fit a number the table can show";
pub const ROUTE_NOT_RECORDED: &str = "A convoy route was not recorded at this hour";
pub const PORTS_NOT_RECORDED: &str = "A naval convoy route's ports were not recorded at this hour";
pub const NO_PATH: &str = "A convoy route with assigned convoys has no recorded path";
pub const PATH_UNREADABLE: &str = "A convoy route's sea-region path could not be decoded at this hour";
const EFFICIENCY_MISSING: &str = "Regional convoy efficiency was not recorded on this row";

pub static CONVOYS: Descriptor = Descriptor {
    name: "naval.convoys",
    version: 1,
    title: "Convoy health by sea region",
    shape: Shape::Table,
    key: "The country's canonical holder slot and sea region id (slot>region); the companion series is keyed by (slot << 32) | region and holds convoy efficiency in thousandths of a percent (0..=100_000), with (slot << 32) | u32::MAX and (u32::MAX << 32) carrying traffic-proof refusals",
    columns: &[
        ColumnSpec::new(COL_VIEWER, CellKind::Value, "The country's canonical holder slot (matching #slot in world.countries)").label("Country"),
        ColumnSpec::new(COL_REGION, CellKind::Value, "The sea region's recorded strategic region id").label("Region"),
        ColumnSpec::new(COL_NAME, CellKind::Text, "The sea region's localised name from the recording's strategic region definitions, or Region <id> as partial with why").label("Sea Region"),
        ColumnSpec::new(COL_EFFICIENCY, CellKind::Value, "Convoy efficiency in the sea region in percent (0..=100%), from RegionalConvoyEfficiency or proven 100% where active convoy routes cross the region").label("Efficiency").unit("%").decimals(PERCENT_DECIMALS),
    ],
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "An hour whose RegionalConvoyEfficiency or CountryLinks table is not complete is refused and marked dark; when ConvoyClients, ResourceOrigins or TradeRoutes is incomplete or a convoyed route lacks a path or ports, explicit RegionalConvoyEfficiency values are kept and unrecorded traffic is marked via the traffic-unknown sentinel so uncrossed regions show as not recorded instead of no traffic; recording gaps clear rows and mark the series dark",
};

const EFF_AT: usize = 0;
const LINKS_AT: usize = 1;
const CLIENTS_AT: usize = 2;
const ORIGINS_AT: usize = 3;
const ROUTES_AT: usize = 4;

const CLIENT_FIELDS: [&str; 7] = ["category", "owner", "other", "route_class", "route_country", "route_other", "convoys_assigned"];
const ORIGIN_FIELDS: [&str; 2] = ["list", "convoys_assigned"];
const ROUTE_FIELDS: [&str; 4] = ["kind", "from", "to", "path"];

pub static DATASET: Dataset = Dataset {
    descriptor: &CONVOYS,
    inputs: &[
        Input { table: TableId::RegionalConvoyEfficiency, columns: &["efficiency"], keyed: false },
        Input { table: TableId::CountryLinks, columns: &["canonical_slot"], keyed: false },
        Input { table: TableId::ConvoyClients, columns: &CLIENT_FIELDS, keyed: false },
        Input { table: TableId::ResourceOrigins, columns: &ORIGIN_FIELDS, keyed: false },
        Input { table: TableId::TradeRoutes, columns: &ROUTE_FIELDS, keyed: false },
    ],
    stored: Stored::Chain,
    seed: Seed::HourBefore,
    series: true,
    open,
};

fn open(_: &Instance, facts: &Facts) -> Box<dyn Fold> {
    Box::new(ConvoyFold::new(Arc::clone(&facts.names), Arc::clone(&facts.definitions)))
}

pub const fn series_key(slot: u32, region: u32) -> u64 {
    ((slot as u64) << 32) | (region as u64)
}

pub const fn split_series_key(key: u64) -> (u32, u32) {
    ((key >> 32) as u32, key as u32)
}

pub fn row_key(slot: u32, region: u32) -> RowKey {
    RowKey::new(format!("{slot}>{region}"))
}

pub fn partial_region_name(region: u32, why: &str) -> TextValue {
    match Text::new(format!("Region {region}")) {
        Ok(text) => TextValue::Partial { text, reason: reason(why), bound: Bound::Partial },
        Err(_) => TextValue::NotRecorded(reason(why)),
    }
}

pub fn table_columns() -> Vec<Column> {
    vec![
        Column::new(COL_VIEWER, "Country").format(Format::Integer),
        Column::new(COL_REGION, "Region").format(Format::Integer),
        Column::new(COL_NAME, "Sea Region"),
        Column::new(COL_EFFICIENCY, "Efficiency").format(Format::RecordedPercent),
    ]
}

fn resolve_region_name(region: u32, names: &Names, definitions: &Definitions) -> TextValue {
    match definitions.strategic_region(region) {
        Ok(Some(def)) => match names.text(&def.name_key) {
            TextValue::Known(text) => TextValue::Known(text),
            TextValue::Partial { reason, .. }
            | TextValue::NotRecorded(reason)
            | TextValue::NotApplicable(reason)
            | TextValue::Pending(reason) => partial_region_name(region, reason.as_str()),
        },
        Ok(None) => partial_region_name(region, &format!("Strategic region {region} is absent from the recording's content definitions")),
        Err(why) => partial_region_name(region, &why),
    }
}

#[derive(Clone, Copy)]
struct Fields {
    eff: usize,
    link_slot: usize,
    client_category: usize,
    client_owner: usize,
    client_other: usize,
    client_route_class: usize,
    client_route_country: usize,
    client_route_other: usize,
    client_assigned: usize,
    origin_list: usize,
    origin_assigned: usize,
    route_kind: usize,
    route_from: usize,
    route_to: usize,
    route_path: usize,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct ClientEntry {
    category: u8,
    owner: u32,
    other: u32,
    route_class: u8,
    route_country: u32,
    route_other: u32,
    convoys_assigned: i32,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct OriginEntry {
    list: u8,
    convoys_assigned: i32,
}

#[derive(Clone, PartialEq, Eq)]
struct RouteEntry {
    kind: u8,
    from: u32,
    to: u32,
    path: Result<Vec<u32>, String>,
}

fn read_client(table: &In<'_>, f: &Fields, slot: u32) -> Option<ClientEntry> {
    Some(ClientEntry {
        category: u8::try_from(table.number(f.client_category, slot)?).ok()?,
        owner: u32::try_from(table.number(f.client_owner, slot)?).ok()?,
        other: u32::try_from(table.number(f.client_other, slot)?).ok()?,
        route_class: u8::try_from(table.number(f.client_route_class, slot)?).ok()?,
        route_country: u32::try_from(table.number(f.client_route_country, slot)?).ok()?,
        route_other: u32::try_from(table.number(f.client_route_other, slot)?).ok()?,
        convoys_assigned: i32::try_from(table.number(f.client_assigned, slot)?).ok()?,
    })
}

fn read_origin(table: &In<'_>, f: &Fields, slot: u32) -> Option<OriginEntry> {
    Some(OriginEntry {
        list: u8::try_from(table.number(f.origin_list, slot)?).ok()?,
        convoys_assigned: i32::try_from(table.number(f.origin_assigned, slot)?).ok()?,
    })
}

fn read_route(table: &In<'_>, f: &Fields, slot: u32) -> Option<RouteEntry> {
    let path = match table.u32s(f.route_path, slot) {
        Some(Ok(list)) => Ok(list),
        Some(Err(e)) => Err(format!("{PATH_UNREADABLE}: {e}")),
        None => Err(PATH_UNREADABLE.to_owned()),
    };
    Some(RouteEntry {
        kind: u8::try_from(table.number(f.route_kind, slot)?).ok()?,
        from: u32::try_from(table.number(f.route_from, slot)?).ok()?,
        to: u32::try_from(table.number(f.route_to, slot)?).ok()?,
        path,
    })
}

fn set_err(slot: &mut Result<(), String>, why: String) -> bool {
    let changed = slot.as_ref().err() != Some(&why);
    *slot = Err(why);
    changed
}

fn eff_cell(value: &Result<i64, String>) -> Cell {
    match value {
        Ok(raw) if *raw < 0 => Cell::Value(Value::NotRecorded(reason(NEGATIVE_EFFICIENCY))),
        Ok(raw) => Cell::Value(Fixed::from_i64(*raw, PERCENT_DECIMALS).map_or_else(|_| Value::NotRecorded(reason(UNSCALED)), Value::known)),
        Err(why) => Cell::Value(Value::NotRecorded(reason(why))),
    }
}

fn eff_reading(value: &Result<i64, String>) -> Reading {
    match value {
        Ok(raw) if *raw < 0 => Reading::Missing(Arc::from(NEGATIVE_EFFICIENCY)),
        Ok(raw) => Reading::Value(*raw),
        Err(why) => Reading::Missing(Arc::from(why.as_str())),
    }
}

pub struct ConvoyFold {
    names: Arc<Names>,
    definitions: Arc<Definitions>,
    region_names: HashMap<u32, TextValue>,
    shown: Shown<u64>,
    series: SeriesOut,
    fields: Fields,
    efficiencies: HashMap<(u32, u32), Option<i64>>,
    links: HashMap<u32, u32>,
    clients_ok: Result<(), String>,
    clients: BTreeMap<u32, ClientEntry>,
    origins_ok: Result<(), String>,
    origins: BTreeMap<(u32, u32), OriginEntry>,
    routes_ok: Result<(), String>,
    routes: HashMap<(u8, u32, u32), RouteEntry>,
    needs_sync: bool,
    refused: bool,
}

impl ConvoyFold {
    pub fn new(names: Arc<Names>, definitions: Arc<Definitions>) -> Self {
        let fields = Fields {
            eff: fold::column(TableId::RegionalConvoyEfficiency, "efficiency"),
            link_slot: fold::column(TableId::CountryLinks, "canonical_slot"),
            client_category: fold::column(TableId::ConvoyClients, "category"),
            client_owner: fold::column(TableId::ConvoyClients, "owner"),
            client_other: fold::column(TableId::ConvoyClients, "other"),
            client_route_class: fold::column(TableId::ConvoyClients, "route_class"),
            client_route_country: fold::column(TableId::ConvoyClients, "route_country"),
            client_route_other: fold::column(TableId::ConvoyClients, "route_other"),
            client_assigned: fold::column(TableId::ConvoyClients, "convoys_assigned"),
            origin_list: fold::column(TableId::ResourceOrigins, "list"),
            origin_assigned: fold::column(TableId::ResourceOrigins, "convoys_assigned"),
            route_kind: fold::column(TableId::TradeRoutes, "kind"),
            route_from: fold::column(TableId::TradeRoutes, "from"),
            route_to: fold::column(TableId::TradeRoutes, "to"),
            route_path: fold::column(TableId::TradeRoutes, "path"),
        };
        Self {
            names,
            definitions,
            region_names: HashMap::new(),
            shown: Shown::new(table_columns()),
            series: SeriesOut::new(ABSENT),
            fields,
            efficiencies: HashMap::new(),
            links: HashMap::new(),
            clients_ok: Ok(()),
            clients: BTreeMap::new(),
            origins_ok: Ok(()),
            origins: BTreeMap::new(),
            routes_ok: Ok(()),
            routes: HashMap::new(),
            needs_sync: true,
            refused: false,
        }
    }

    fn region_name_for(&mut self, region: u32) -> TextValue {
        if let Some(cached) = self.region_names.get(&region) {
            return cached.clone();
        }
        let resolved = resolve_region_name(region, &self.names, &self.definitions);
        self.region_names.insert(region, resolved.clone());
        resolved
    }

    fn sync_clients(&mut self, table: &In<'_>) -> bool {
        if !table.complete() {
            self.clients.clear();
            return set_err(&mut self.clients_ok, format!("Convoy clients were not recorded at this hour: {}", table.refusal(TableId::ConvoyClients)));
        }
        if self.needs_sync || table.whole || table.moved || self.clients_ok.is_err() {
            self.clients.clear();
            for (slot, key) in table.rows() {
                if let Some(entry) = read_client(table, &self.fields, slot) {
                    self.clients.insert(key as u32, entry);
                }
            }
            self.clients_ok = Ok(());
            return true;
        }
        let mut changed = false;
        for &(_, key) in table.deleted() {
            changed |= self.clients.remove(&(key as u32)).is_some();
        }
        for (slot, key) in table.touched() {
            let id = key as u32;
            match read_client(table, &self.fields, slot) {
                Some(entry) => {
                    if self.clients.get(&id) != Some(&entry) {
                        self.clients.insert(id, entry);
                        changed = true;
                    }
                }
                None => {
                    changed |= self.clients.remove(&id).is_some();
                }
            }
        }
        changed
    }

    fn sync_origins(&mut self, table: &In<'_>) -> bool {
        if !table.complete() {
            self.origins.clear();
            return set_err(&mut self.origins_ok, format!("Resource origins were not recorded at this hour: {}", table.refusal(TableId::ResourceOrigins)));
        }
        if self.needs_sync || table.whole || table.moved || self.origins_ok.is_err() {
            self.origins.clear();
            for (slot, key) in table.rows() {
                let state = (key >> 32) as u32;
                let country = key as u32;
                if let Some(entry) = read_origin(table, &self.fields, slot) {
                    self.origins.insert((state, country), entry);
                }
            }
            self.origins_ok = Ok(());
            return true;
        }
        let mut changed = false;
        for &(_, key) in table.deleted() {
            changed |= self.origins.remove(&((key >> 32) as u32, key as u32)).is_some();
        }
        for (slot, key) in table.touched() {
            let pair = ((key >> 32) as u32, key as u32);
            match read_origin(table, &self.fields, slot) {
                Some(entry) => {
                    if self.origins.get(&pair) != Some(&entry) {
                        self.origins.insert(pair, entry);
                        changed = true;
                    }
                }
                None => {
                    changed |= self.origins.remove(&pair).is_some();
                }
            }
        }
        changed
    }

    fn sync_routes(&mut self, table: &In<'_>) -> bool {
        if !table.complete() {
            self.routes.clear();
            return set_err(&mut self.routes_ok, format!("Trade routes were not recorded at this hour: {}", table.refusal(TableId::TradeRoutes)));
        }
        if self.needs_sync || table.whole || table.moved || self.routes_ok.is_err() {
            self.routes.clear();
            for (slot, key) in table.rows() {
                let country = (key >> 40) as u32;
                let class = (key >> 32) as u8;
                let other = key as u32;
                if let Some(entry) = read_route(table, &self.fields, slot) {
                    self.routes.insert((class, country, other), entry);
                }
            }
            self.routes_ok = Ok(());
            return true;
        }
        let mut changed = false;
        for &(_, key) in table.deleted() {
            let country = (key >> 40) as u32;
            let class = (key >> 32) as u8;
            let other = key as u32;
            changed |= self.routes.remove(&(class, country, other)).is_some();
        }
        for (slot, key) in table.touched() {
            let k = ((key >> 32) as u8, (key >> 40) as u32, key as u32);
            match read_route(table, &self.fields, slot) {
                Some(entry) => {
                    if self.routes.get(&k) != Some(&entry) {
                        self.routes.insert(k, entry);
                        changed = true;
                    }
                }
                None => {
                    changed |= self.routes.remove(&k).is_some();
                }
            }
        }
        changed
    }

    fn sync_eff(&mut self, table: &In<'_>, rebuild: bool) -> bool {
        if rebuild || table.whole || table.moved {
            self.efficiencies.clear();
            for (slot, key) in table.rows() {
                self.efficiencies.insert(((key >> 32) as u32, key as u32), table.number(self.fields.eff, slot));
            }
            return true;
        }
        let mut changed = false;
        for &(_, key) in table.deleted() {
            changed |= self.efficiencies.remove(&((key >> 32) as u32, key as u32)).is_some();
        }
        for (slot, key) in table.touched() {
            let pair = ((key >> 32) as u32, key as u32);
            let next = table.number(self.fields.eff, slot);
            if self.efficiencies.get(&pair) != Some(&next) {
                self.efficiencies.insert(pair, next);
                changed = true;
            }
        }
        changed
    }

    fn sync_links(&mut self, table: &In<'_>, rebuild: bool) -> bool {
        if rebuild || table.whole || table.moved {
            self.links.clear();
            for (slot, key) in table.rows() {
                if let (Ok(raw), Some(canonical)) = (u32::try_from(key), table.number(self.fields.link_slot, slot).and_then(|v| u32::try_from(v).ok())) {
                    self.links.insert(raw, canonical);
                }
            }
            return true;
        }
        let mut changed = false;
        for &(_, key) in table.deleted() {
            if let Ok(raw) = u32::try_from(key) {
                changed |= self.links.remove(&raw).is_some();
            }
        }
        for (slot, key) in table.touched() {
            if let Ok(raw) = u32::try_from(key) {
                let next = table.number(self.fields.link_slot, slot).and_then(|v| u32::try_from(v).ok());
                if self.links.get(&raw).copied() != next {
                    match next {
                        Some(canonical) => {
                            self.links.insert(raw, canonical);
                        }
                        None => {
                            self.links.remove(&raw);
                        }
                    }
                    changed = true;
                }
            }
        }
        changed
    }

    fn publish(&mut self) {
        let mut live: BTreeMap<u64, Result<i64, String>> = BTreeMap::new();
        for (&(raw, region), &eff) in &self.efficiencies {
            if region == TRAFFIC_UNKNOWN_REGION {
                continue;
            }
            let Some(&slot) = self.links.get(&raw) else { continue };
            if slot == u32::MAX {
                continue;
            }
            let key = series_key(slot, region);
            let reading = match eff {
                Some(v) => Ok(v),
                None => Err(EFFICIENCY_MISSING.to_owned()),
            };
            live.entry(key)
                .and_modify(|held| match (held.as_mut(), &reading) {
                    (Ok(prev), Ok(next)) => *prev = (*prev).min(*next),
                    (Ok(_), Err(why)) => *held = Err(why.clone()),
                    (Err(_), _) => {}
                })
                .or_insert(reading);
        }

        let world_traffic_err = self
            .clients_ok
            .as_ref()
            .err()
            .or_else(|| self.origins_ok.as_ref().err())
            .or_else(|| self.routes_ok.as_ref().err())
            .cloned();

        let mut slot_traffic_err: BTreeMap<u32, String> = BTreeMap::new();
        if world_traffic_err.is_none() {
            let mut apply_route = |slot: u32, route_key: (u8, u32, u32)| {
                if slot == u32::MAX {
                    return;
                }
                let Some(route) = self.routes.get(&route_key) else {
                    slot_traffic_err.entry(slot).or_insert_with(|| ROUTE_NOT_RECORDED.to_owned());
                    return;
                };
                match route.kind {
                    NAVAL_ROUTE => match &route.path {
                        Ok(path) if path.is_empty() && (route.from == 0 || route.to == 0) => {
                            slot_traffic_err.entry(slot).or_insert_with(|| PORTS_NOT_RECORDED.to_owned());
                        }
                        Ok(path) => {
                            for &region in path {
                                if region != TRAFFIC_UNKNOWN_REGION {
                                    live.entry(series_key(slot, region)).or_insert(Ok(SCALE));
                                }
                            }
                        }
                        Err(why) => {
                            slot_traffic_err.entry(slot).or_insert_with(|| why.clone());
                        }
                    },
                    NO_ROUTE => {
                        slot_traffic_err.entry(slot).or_insert_with(|| NO_PATH.to_owned());
                    }
                    _ => {}
                }
            };

            for client in self.clients.values() {
                if client.convoys_assigned == 0 {
                    continue;
                }
                let raw = match client.category {
                    IMPORT | SUPPLY_TRANSFER => client.owner,
                    LEND_LEASE | MARKET => client.other,
                    _ => continue,
                };
                if let Some(&slot) = self.links.get(&raw) {
                    apply_route(slot, (client.route_class, client.route_country, client.route_other));
                }
            }
            for (&(state, raw), origin) in &self.origins {
                if origin.list != 0 || origin.convoys_assigned == 0 {
                    continue;
                }
                if let Some(&slot) = self.links.get(&raw) {
                    apply_route(slot, (0, raw, state));
                }
            }
        }

        let old_rows: BTreeSet<u64> = self.shown.ids().collect();
        let live_keys: BTreeSet<u64> = live.keys().copied().collect();
        for stale in old_rows.difference(&live_keys) {
            self.shown.remove(*stale);
        }
        for (&key, reading) in &live {
            let (slot, region) = split_series_key(key);
            let name = self.region_name_for(region);
            let cells = vec![
                count(Some(i64::from(slot)), None, None),
                count(Some(i64::from(region)), None, None),
                Cell::Text(name),
                eff_cell(reading),
            ];
            self.shown.set(key, row_key(slot, region), cells);
        }

        let mut want_series: BTreeMap<u64, Reading> = live.iter().filter(|&(&k, _)| k != RECORDED).map(|(&k, r)| (k, eff_reading(r))).collect();
        if let Some(why) = world_traffic_err {
            want_series.insert(WORLD_TRAFFIC_UNKNOWN_KEY, Reading::Missing(Arc::from(why)));
        } else {
            for (slot, why) in slot_traffic_err {
                let k = series_key(slot, TRAFFIC_UNKNOWN_REGION);
                if k != RECORDED {
                    want_series.insert(k, Reading::Missing(Arc::from(why)));
                }
            }
        }

        let stale_series: Vec<u64> = self.series.keys().filter(|k| !want_series.contains_key(k)).collect();
        for key in stale_series {
            self.series.gone(key);
        }
        for (key, reading) in want_series {
            self.series.set(key, reading);
        }
    }
}

impl Fold for ConvoyFold {
    fn hour(&mut self, at: &Hour<'_>) {
        self.series.begin(at.hour);
        if at.fresh {
            self.needs_sync = true;
        }
        let eff = at.input(EFF_AT);
        let links = at.input(LINKS_AT);
        let clients_changed = self.sync_clients(&at.input(CLIENTS_AT));
        let origins_changed = self.sync_origins(&at.input(ORIGINS_AT));
        let routes_changed = self.sync_routes(&at.input(ROUTES_AT));

        if !eff.complete() || !links.complete() {
            self.efficiencies.clear();
            self.links.clear();
            let why = if !eff.complete() {
                format!("Convoy health is not known at this hour: {}", eff.refusal(TableId::RegionalConvoyEfficiency))
            } else {
                format!("Convoy health cannot be attributed at this hour: {}", links.refusal(TableId::CountryLinks))
            };
            self.series.dark(Dark::Blind(Arc::from(why.as_str())));
            if !self.refused || eff.moved || links.moved || self.shown.shown().missing.as_deref() != Some(why.as_str()) {
                self.shown.clear();
                self.shown.populate(Population::default());
                self.shown.refuse(Some(Arc::from(why)));
                self.refused = true;
            }
            self.needs_sync = false;
            return;
        }

        let rebuild = self.needs_sync || self.refused;
        let eff_changed = self.sync_eff(&eff, rebuild);
        let links_changed = self.sync_links(&links, rebuild);
        let became_lit = self.series.lit();

        if self.refused {
            self.shown.refuse(None);
            self.refused = false;
        }
        self.needs_sync = false;

        if rebuild || became_lit || eff_changed || links_changed || clients_changed || origins_changed || routes_changed {
            self.publish();
        }
    }

    fn gap(&mut self, why: &str) {
        let names = Arc::clone(&self.names);
        let definitions = Arc::clone(&self.definitions);
        let mut shown = std::mem::replace(&mut self.shown, Shown::new(Vec::new()));
        *self = Self::new(names, definitions);
        shown.clear();
        shown.populate(Population::default());
        shown.refuse(Some(Arc::from(why)));
        self.shown = shown;
        self.refused = true;
    }

    fn gap_at(&mut self, hour: i32, why: &str) {
        let mut series = std::mem::replace(&mut self.series, SeriesOut::new(ABSENT));
        self.gap(why);
        series.begin(hour);
        series.dark(Dark::Gap(Arc::from(why)));
        self.series = series;
    }

    fn take(&mut self, out: &mut Vec<u8>) -> bool {
        self.shown.take(out)
    }


    fn settle(&mut self) -> bool {

        self.shown.settle()

    }

    fn take_day(&mut self, out: &mut Vec<u8>) -> bool {
        self.shown.take_day(out)
    }

    fn fault(&self) -> Option<&str> {
        self.shown.fault()
    }

    fn series(&mut self) -> Option<&mut SeriesOut> {
        Some(&mut self.series)
    }

    fn shown(&self) -> &State {
        self.shown.shown()
    }

    fn state(&self) -> std::sync::Arc<State> {
        self.shown.state()
    }
}

#[cfg(test)]
mod tests {
    use dataset::definitions::{Decision, DefinitionSource, Focus, Goal, Hasher, Idea, LeaderTrait, Operation, StrategicRegion, TokenOf};
    use dataset::level::Held;
    use dataset::testing::{Campaign, recording, snapshot};
    use dataset::Registration;
    use replay_data::rows::{ConvoyClientRow, CountryLinkRow, RegionalConvoyEfficiencyRow, ResourceOriginRow, TradeRouteRow};
    use timeline::Span;

    use super::*;

    struct ConvoyDefs;

    impl DefinitionSource for ConvoyDefs {
        fn idea(&self, _: &str) -> Result<Option<Idea>, String> { Ok(None) }
        fn idea_category(&self, _: &str) -> Result<Option<String>, String> { Ok(None) }
        fn decision(&self, _: &str) -> Result<Option<Decision>, String> { Ok(None) }
        fn focus(&self, _: &str) -> Result<Option<Focus>, String> { Ok(None) }
        fn faction_template(&self, _: &str, _: &mut TokenOf<'_>) -> Result<Option<String>, String> { Ok(None) }
        fn faction_goal(&self, _: &str, _: &mut TokenOf<'_>) -> Result<Option<Goal>, String> { Ok(None) }
        fn leader_trait(&self, _: u32) -> Result<Option<LeaderTrait>, String> { Ok(None) }
        fn operation(&self, _: &str) -> Result<Option<Operation>, String> { Ok(None) }

        fn strategic_region(&self, id: u32) -> Result<Option<StrategicRegion>, String> {
            Ok((10..=15).contains(&id).then(|| StrategicRegion {
                name_key: format!("ZZ_CONVOY_SEA_{id}"),
                sea: Ok(true),
                naval_terrain: None,
            }))
        }

        fn digest(&self, hash: &mut Hasher) {
            hash.update(b"naval-convoys-test-defs/v1");
        }
    }

    fn test_facts() -> Facts {
        let mut names = Names::default();
        for id in 10..=14 {
            names.insert(format!("ZZ_CONVOY_SEA_{id}"), format!("Tarnreach Sea {id}"));
        }
        Facts {
            names: Arc::new(names),
            definitions: Arc::new(Definitions::with_source(Arc::new(ConvoyDefs))),
            ..Facts::default()
        }
    }

    #[test]
    fn convoys_fold_combines_explicit_efficiency_proven_traffic_unknown_routes_and_gaps() {
        let rec = recording(1, |s, h| {
            let links = [CountryLinkRow { id: 100, canonical_slot: 1 }, CountryLinkRow { id: 200, canonical_slot: 2 }];
            match h {
                0 => {
                    snapshot(s, TableId::CountryLinks, &links);
                    snapshot(s, TableId::RegionalConvoyEfficiency, &[
                        RegionalConvoyEfficiencyRow { country: 100, region: 10, efficiency: 72_500 },
                    ]);
                    snapshot(s, TableId::ConvoyClients, &[
                        ConvoyClientRow { handle: 1, category: IMPORT, owner: 100, other: 200, route_class: 1, route_country: 100, route_other: 200, convoys_assigned: 12, ..Default::default() },
                    ]);
                    snapshot(s, TableId::ResourceOrigins, &[
                        ResourceOriginRow { country: 200, state: 5, list: 0, convoys_assigned: 4, ..Default::default() },
                    ]);
                    snapshot(s, TableId::TradeRoutes, &[
                        TradeRouteRow { country: 100, class: 1, other: 200, kind: NAVAL_ROUTE, from: 1, to: 2, path: vec![10, 11], ..Default::default() },
                        TradeRouteRow { country: 200, class: 0, other: 5, kind: NAVAL_ROUTE, from: 3, to: 4, path: vec![12], ..Default::default() },
                    ]);
                }
                1 => {
                    snapshot(s, TableId::CountryLinks, &links);
                    snapshot(s, TableId::RegionalConvoyEfficiency, &[
                        RegionalConvoyEfficiencyRow { country: 100, region: 10, efficiency: 60_000 },
                    ]);
                    snapshot(s, TableId::ConvoyClients, &[
                        ConvoyClientRow { handle: 1, category: IMPORT, owner: 100, other: 200, route_class: 1, route_country: 100, route_other: 200, convoys_assigned: 12, ..Default::default() },
                    ]);
                    snapshot::<ResourceOriginRow>(s, TableId::ResourceOrigins, &[]);
                    snapshot::<TradeRouteRow>(s, TableId::TradeRoutes, &[]);
                }
                2 => {
                    snapshot(s, TableId::CountryLinks, &links);
                    snapshot(s, TableId::RegionalConvoyEfficiency, &[
                        RegionalConvoyEfficiencyRow { country: 100, region: 10, efficiency: 85_000 },
                    ]);
                    snapshot::<ConvoyClientRow>(s, TableId::ConvoyClients, &[]);
                    snapshot::<ResourceOriginRow>(s, TableId::ResourceOrigins, &[]);
                }
                3 => {
                    snapshot(s, TableId::CountryLinks, &links);
                    snapshot::<ConvoyClientRow>(s, TableId::ConvoyClients, &[]);
                    snapshot::<ResourceOriginRow>(s, TableId::ResourceOrigins, &[]);
                    snapshot::<TradeRouteRow>(s, TableId::TradeRoutes, &[]);
                }
                4 => {
                    snapshot(s, TableId::CountryLinks, &links);
                    snapshot(s, TableId::RegionalConvoyEfficiency, &[
                        RegionalConvoyEfficiencyRow { country: 100, region: 10, efficiency: 95_000 },
                    ]);
                    snapshot::<ConvoyClientRow>(s, TableId::ConvoyClients, &[]);
                    snapshot::<ResourceOriginRow>(s, TableId::ResourceOrigins, &[]);
                    snapshot::<TradeRouteRow>(s, TableId::TradeRoutes, &[]);
                }
                5 => {}
                6 => {
                    snapshot(s, TableId::CountryLinks, &links);
                    snapshot(s, TableId::RegionalConvoyEfficiency, &[
                        RegionalConvoyEfficiencyRow { country: 100, region: 10, efficiency: 50_000 },
                    ]);
                    snapshot::<ConvoyClientRow>(s, TableId::ConvoyClients, &[]);
                    snapshot::<ResourceOriginRow>(s, TableId::ResourceOrigins, &[]);
                    snapshot::<TradeRouteRow>(s, TableId::TradeRoutes, &[]);
                }
                _ => {}
            }
        });
        let campaign = Campaign {
            facts: test_facts(),
            recording: rec,
            stretches: vec![(0, 0, 4), (0, 6, 6)],
            span: Span::new(0, 6).unwrap(),
            witnessed: BTreeMap::new(),
        };
        let reg = Registration::Chain(&DATASET);
        let instance = CONVOYS.instance(CONVOYS.defaults());
        bake::testing::check_dataset(&campaign, reg, &instance, &[2, 5]).unwrap();
        let states = bake::testing::states(&campaign, reg, &instance);
        let series = bake::testing::series(&campaign, reg, &instance);

        assert_eq!(series.at(0, series_key(1, 10)), Held::Value(72_500));
        assert_eq!(series.at(0, series_key(1, 11)), Held::Value(SCALE));
        assert_eq!(series.at(0, series_key(2, 12)), Held::Value(SCALE));
        assert_eq!(series.at(0, series_key(1, TRAFFIC_UNKNOWN_REGION)), Held::Absent);
        let r11 = states[&0].table.position(&row_key(1, 11)).expect("proven 100% row");
        assert_eq!(states[&0].table.cell(r11, states[&0].table.column(COL_NAME).unwrap()), &Cell::Text(TextValue::Known(Text::new("Tarnreach Sea 11").unwrap())));

        assert_eq!(series.at(1, series_key(1, 10)), Held::Value(60_000));
        assert!(matches!(series.at(1, series_key(1, TRAFFIC_UNKNOWN_REGION)), Held::Missing(why) if why.as_ref() == ROUTE_NOT_RECORDED));

        assert_eq!(series.at(2, series_key(1, 10)), Held::Value(85_000));
        assert!(matches!(series.at(2, WORLD_TRAFFIC_UNKNOWN_KEY), Held::Missing(why) if why.contains("Trade routes")));

        assert!(states[&3].missing.is_some());
        assert!(series.dark(3).is_some());

        assert!(states[&5].missing.is_some());
        assert!(series.dark(5).is_some());

        assert_eq!(series.at(6, series_key(1, 10)), Held::Value(50_000));
    }

    #[test]
    fn naval_convoys_stored_bytes_and_version_pin() {
        let rec = recording(1, |s, h| {
            if h >= 72 {
                return;
            }
            let links: Vec<CountryLinkRow> = (0_u32..4).map(|i| CountryLinkRow { id: 1000 + i, canonical_slot: i }).collect();
            let day = i64::from(h / 24);
            let mut effs = Vec::new();
            let mut clients = Vec::new();
            let mut routes = Vec::new();
            for i in 0_u32..4 {
                effs.push(RegionalConvoyEfficiencyRow {
                    country: 1000 + i,
                    region: 10 + (i % 3),
                    efficiency: 70_000 + i64::from(i) * 5_000 - day * 3_000,
                });
                clients.push(ConvoyClientRow {
                    handle: i + 1,
                    category: IMPORT,
                    owner: 1000 + i,
                    other: 1000 + ((i + 1) % 4),
                    route_class: 1,
                    route_country: 1000 + i,
                    route_other: 1000 + ((i + 1) % 4),
                    convoys_assigned: 8,
                    ..Default::default()
                });
                routes.push(TradeRouteRow {
                    country: 1000 + i,
                    class: 1,
                    other: 1000 + ((i + 1) % 4),
                    kind: NAVAL_ROUTE,
                    from: 1,
                    to: 2,
                    path: vec![10 + (i % 3), 13],
                    ..Default::default()
                });
            }
            snapshot(s, TableId::CountryLinks, &links);
            snapshot(s, TableId::RegionalConvoyEfficiency, &effs);
            snapshot(s, TableId::ConvoyClients, &clients);
            snapshot::<ResourceOriginRow>(s, TableId::ResourceOrigins, &[]);
            snapshot(s, TableId::TradeRoutes, &routes);
        });
        let campaign = Campaign {
            facts: test_facts(),
            recording: rec,
            stretches: vec![(0, 0, 71)],
            span: Span::new(0, 71).unwrap(),
            witnessed: BTreeMap::new(),
        };
        let reg = Registration::Chain(&DATASET);
        let instance = CONVOYS.instance(CONVOYS.defaults());
        bake::testing::check_dataset(&campaign, reg, &instance, &[24, 48]).unwrap();
        bake::testing::assert_pin(&campaign, reg, &instance, &[24, 48], 1, "3483 bytes f68876198d7970c0d25f27d887088b593c40206f6d2d21da9b6b20c83540e8c8");
    }
}
