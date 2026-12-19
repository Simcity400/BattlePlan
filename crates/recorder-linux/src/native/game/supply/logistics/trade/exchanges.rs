use super::{
    Block, CLIENT_ASSIGNED, CLIENT_COUNTRY, CLIENT_EFFICIENCY_A, CLIENT_EFFICIENCY_B,
    CLIENT_REQUIRED, Nation, Result, Rva, Trade, canonical, country, resources::Descriptor,
};
use engine_resources::cresource_exchange as exchange;
use replay_data::rows::{ResourceExchangeRow, TableRows};
use std::collections::HashMap;

const EXCHANGE: Rva = Rva(0x43bce48);
const EXPORTER_RESOURCES: usize = 0x78;
const IMPORTER: usize = 0x80;
const RESOURCE: usize = 0x88;
const DELIVERED: usize = 0x90;
const REQUIRED_FACTORIES: usize = 0xd8;
const ASSIGNED_FACTORIES: usize = 0xdc;
const NO_TRADE_INFLUENCE: usize = 0xe0;
const NO_RESOURCES: usize = 0xe1;
type Body = Block<{ NO_RESOURCES + 1 }>;

pub(super) struct Import<'a> {
    pub(super) importer: &'a Nation,
    pub(super) exporter: &'a Nation,
    pub(super) body: Body,
    pointer: usize,
    ordinal: u32,
}

impl<'a> Trade<'a> {
    pub(super) fn imports(&self) -> Result<Vec<Import<'a>>> {
        let game = self.game;
        let links = self.links?;
        let nations = self.nations?;
        let mut imports = Vec::new();
        let exporters: HashMap<_, _> = nations
            .iter()
            .map(|nation| (nation.resources, nation))
            .collect();
        for importer in nations {
            let pointers = game.pointers(importer.resources, country::IMPORT_ROUTES)?;
            for (ordinal, pointer) in pointers.into_iter().enumerate() {
                let body = Body::read(game, pointer)?;
                if body.pointer(0)? != game.site(EXCHANGE)?
                    || body.field::<u8>(exchange::REGISTERED)? == 0
                    || canonical(links, body.field(CLIENT_COUNTRY)?)?
                        != importer.country.canonical_slot
                    || canonical(links, body.field(IMPORTER)?)? != importer.country.canonical_slot
                {
                    return Err("native trade exchange type, registration or importer mismatch");
                }
                let exporter = *exporters
                    .get(&body.pointer(EXPORTER_RESOURCES)?)
                    .ok_or("native trade exporter outside resource roster")?;
                if exporter.resources == importer.resources {
                    return Err("native trade exchange has matching endpoints");
                }
                imports.push(Import {
                    importer,
                    exporter,
                    body,
                    pointer,
                    ordinal: ordinal as u32,
                });
            }
        }
        Ok(imports)
    }

    pub(super) fn exchanges(
        &self,
        imports: &[Import<'_>],
        descriptors: &[Descriptor],
    ) -> Result<TableRows> {
        let mut rows = Vec::with_capacity(imports.len());
        let mut orders = HashMap::new();
        for import in imports {
            let body = &import.body;
            let pointer = body.pointer(RESOURCE)?;
            let ordinal = descriptors
                .iter()
                .position(|resource| resource.address == pointer)
                .ok_or("native trade resource outside database")?;
            let resource = ordinal as u32 + 1;
            let exporter = import.exporter.resources;
            let order = match orders.entry((exporter, resource)) {
                std::collections::hash_map::Entry::Occupied(entry) => entry.into_mut(),
                std::collections::hash_map::Entry::Vacant(entry) => {
                    let buckets = self.game.array(
                        exporter,
                        country::EXPORT_BUCKETS,
                        country::EXPORT_BUCKET_STRIDE,
                    )?;
                    if buckets.count as usize != descriptors.len() + 1 {
                        return Err("native export buckets disagree with resource database");
                    }
                    let address = buckets
                        .element(resource, country::EXPORT_BUCKET_STRIDE)
                        .ok_or("missing native export bucket")?;
                    let mut order = HashMap::new();
                    for (index, pointer) in self.game.pointers(address, 0)?.into_iter().enumerate()
                    {
                        if order.insert(pointer, index as u32).is_some() {
                            return Err("duplicate native trade export");
                        }
                    }
                    entry.insert(order)
                }
            };
            rows.push(ResourceExchangeRow {
                id: body.field(exchange::REFERENCE)?,
                exporter: self.game.field(exporter, country::OWNER)?,
                importer: body.field(IMPORTER)?,
                resource,
                import_ordinal: import.ordinal,
                export_ordinal: *order
                    .get(&import.pointer)
                    .ok_or("native trade absent from export roster")?,
                convoys_assigned: body.field(CLIENT_ASSIGNED)?,
                convoys_required: body.field(CLIENT_REQUIRED)?,
                efficiency_a: body.field(CLIENT_EFFICIENCY_A)?,
                efficiency_b: body.field(CLIENT_EFFICIENCY_B)?,
                delivered: body.field(DELIVERED)?,
                required_factories: body.field(REQUIRED_FACTORIES)?,
                assigned_factories: body.field(ASSIGNED_FACTORIES)?,
                no_trade_influence: body.field(NO_TRADE_INFLUENCE)?,
                no_resources: body.field(NO_RESOURCES)?,
            });
        }
        rows.sort_unstable_by_key(|row| row.id);
        if rows.windows(2).any(|pair| pair[0].id == pair[1].id) {
            return Err("duplicate native trade exchange handle");
        }
        Ok(TableRows::ResourceExchanges(rows))
    }
}
