use super::operations::{COUNTRY_TOKENS, TOKEN_MANAGER};
use super::{
    Array, Block, COUNTRY_INTEL, Country, Game, INTEL_TABLE, Result, Rva, TableRows, intel,
};
use engine_intelligence::{ccountry_intel_network as network, intel_sources as source};
use replay_data::rows::{IntelContributionRow, IntelSourceRow};

const STATIC_POOL: Rva = Rva(0x43a7800);
const DYNAMIC_POOL: Rva = Rva(0x43a76f0);
const STATIC_SOURCE: Rva = Rva(0x43a7788);
const REFERENCE: Rva = Rva(0x43a78a8);
const STATIC_POOL_STRIDE: usize = 0x40;
const POOL_SOURCES: usize = 0x20;
const NEXT_ID: usize = 0x38;
const RADARS_POOL: usize = 0x10d0;
const RADARS: Rva = Rva(0x4484a90);

impl Game {
    pub(super) fn source_rows(
        &self,
        state: usize,
        countries: &[Country],
        links: Array,
        networks: &[network::Summary],
    ) -> Result<[TableRows; 2]> {
        let mut contributions = Vec::new();
        let mut sources = Vec::new();
        let reserved = self.reserved_intel_country(state)?;
        for &country in countries.iter().chain([&reserved]) {
            let root = self.pointer(country.pointer, INTEL_TABLE)?;
            if root == 0 && country.id != 0 {
                continue;
            }
            self.check(
                root,
                COUNTRY_INTEL,
                "native intelligence source table type mismatch",
            )?;
            let owner = country.id;
            let raw_owner = self.field(root, intel::OWNER)?;
            self.verify_intel_owner(country, raw_owner, links)?;
            let dynamic_count = self.intel_contributions(owner, root, &mut contributions)?;
            let static_count = self.static_sources(owner, root, &mut sources)?;
            let radar = country.pointer + RADARS_POOL;
            self.check(
                radar,
                RADARS,
                "native radar intelligence holder type mismatch",
            )?;
            let token = self.pointer(country.pointer, COUNTRY_TOKENS)?;
            self.check(
                token,
                TOKEN_MANAGER,
                "native token intelligence holder type mismatch",
            )?;
            if self.pointer(token, 8)? != country.pointer {
                return Err("native token intelligence holder owner mismatch");
            }
            let references = [
                root + source::CHEAT_REFERENCE,
                radar + source::RADAR_REFERENCE,
                token + source::TOKEN_REFERENCE,
            ];
            for (kind, pointer) in references.into_iter().enumerate() {
                sources.push(self.source_reference(pointer, owner, kind as u32, 0)?);
            }
            sources.push(IntelSourceRow {
                owner,
                pool: u32::MAX,
                source: u32::MAX,
                ordinal: u32::MAX,
                count: static_count,
                other_count: dynamic_count,
                discriminant: self.field(root, source::LIFETIME)?,
                reference_country: raw_owner,
                ..Default::default()
            });
        }
        for network in networks {
            sources.push(self.source_reference(
                network.native_pointer + network::STATIC_SOURCE_REFERENCE,
                network.owner_country,
                3,
                network.target_country,
            )?);
        }
        Ok([
            TableRows::IntelContributions(contributions),
            TableRows::IntelSources(sources),
        ])
    }

    fn source_reference(
        &self,
        pointer: usize,
        owner: u32,
        kind: u32,
        target: u32,
    ) -> Result<IntelSourceRow> {
        let reference = Block::<24>::read(self, pointer)?;
        if reference.pointer(0)? != self.site(REFERENCE)? {
            return Err("native intelligence source reference type mismatch");
        }
        Ok(IntelSourceRow {
            owner,
            pool: u32::MAX,
            source: kind,
            ordinal: target,
            reference_country: reference.field(8)?,
            reference_pool: reference.field(12)?,
            id: reference.field(16)?,
            discriminant: reference.field(20)?,
            ..Default::default()
        })
    }

    fn static_sources(
        &self,
        owner: u32,
        root: usize,
        rows: &mut Vec<IntelSourceRow>,
    ) -> Result<u32> {
        let pools = self.array(root, source::STATIC_POOLS, STATIC_POOL_STRIDE)?;
        let mut entries = Vec::new();
        for pool in 0..pools.count {
            let address = pools
                .element(pool, STATIC_POOL_STRIDE)
                .ok_or("native intelligence static pool outside vector")?;
            let body = Block::<STATIC_POOL_STRIDE>::read(self, address)?;
            if body.pointer(0)? != self.site(STATIC_POOL)? {
                return Err("native intelligence static pool type mismatch");
            }
            let sources = Array::from_header(body.field(POOL_SOURCES)?, source::SOURCE_STRIDE)
                .ok_or("native intelligence source vector invalid")?;
            for source in 0..sources.count {
                let pointer = sources
                    .element(source, source::SOURCE_STRIDE)
                    .ok_or("native intelligence source outside vector")?;
                let item = Block::<{ source::SOURCE_STRIDE }>::read(self, pointer)?;
                if item.pointer(0)? != self.site(STATIC_SOURCE)? {
                    return Err("native intelligence static source type mismatch");
                }
                source::keyed(self, pointer, source::SOURCE_VALUES, &mut entries)?;
                for (ordinal, entry) in entries.iter().enumerate() {
                    let [civilian, army, navy, air] = entry.values;
                    rows.push(IntelSourceRow {
                        owner,
                        pool,
                        source,
                        ordinal: ordinal as u32,
                        target: entry.target,
                        civilian,
                        army,
                        navy,
                        air,
                        ..Default::default()
                    });
                }
                rows.push(IntelSourceRow {
                    owner,
                    pool,
                    source,
                    ordinal: u32::MAX,
                    count: entries.len() as u32,
                    id: item.field(source::SOURCE_ID)?,
                    removed: item.field(source::SOURCE_REMOVED)?,
                    ..Default::default()
                });
            }
            rows.push(IntelSourceRow {
                owner,
                pool,
                source: u32::MAX,
                ordinal: u32::MAX,
                count: sources.count,
                next_id: body.field(NEXT_ID)?,
                ..Default::default()
            });
        }
        Ok(pools.count)
    }

    fn intel_contributions(
        &self,
        owner: u32,
        root: usize,
        rows: &mut Vec<IntelContributionRow>,
    ) -> Result<u32> {
        let mut push = |kind, pool, ordinal, target, [civilian, army, navy, air]: [i64; 4]| {
            rows.push(IntelContributionRow {
                owner,
                kind,
                pool,
                ordinal,
                target,
                civilian,
                army,
                navy,
                air,
            });
        };
        let mut dense = source::Dense::default();
        for (kind, offset) in [(0, source::ALLIED), (1, source::CRYPTOLOGY)] {
            source::dense(self, root, offset, &mut dense)?;
            for entry in &dense.entries {
                push(kind, 0, entry.ordinal, entry.ordinal as i32, entry.values);
            }
            push(kind, 0, u32::MAX, dense.count as i32, [0; 4]);
        }
        let mut pools = Vec::new();
        for (kind, offset) in [
            (2, source::STATIC_CONTRIBUTIONS),
            (3, source::DYNAMIC_CONTRIBUTIONS),
            (4, source::PRIOR_CONTRIBUTIONS),
        ] {
            source::contributions(self, root, offset, &mut pools)?;
            for (pool, entries) in pools.iter().enumerate() {
                for (ordinal, entry) in entries.iter().enumerate() {
                    push(
                        kind,
                        pool as u32,
                        ordinal as u32,
                        entry.target,
                        entry.values,
                    );
                }
                push(kind, pool as u32, u32::MAX, entries.len() as i32, [0; 4]);
            }
            push(kind, u32::MAX, u32::MAX, pools.len() as i32, [0; 4]);
        }
        let dynamics = self.array(root, source::DYNAMIC_POOLS, source::DYNAMIC_POOL_STRIDE)?;
        let mut entries = Vec::new();
        for pool in 0..dynamics.count {
            let address = dynamics
                .element(pool, source::DYNAMIC_POOL_STRIDE)
                .ok_or("native intelligence dynamic pool outside vector")?;
            self.check(
                address,
                DYNAMIC_POOL,
                "native intelligence dynamic pool type mismatch",
            )?;
            for (kind, offset) in [
                (5, source::DYNAMIC_VALUES),
                (6, source::DYNAMIC_ACCUMULATORS),
            ] {
                source::keyed(self, address, offset, &mut entries)?;
                for (ordinal, entry) in entries.iter().enumerate() {
                    push(kind, pool, ordinal as u32, entry.target, entry.values);
                }
                push(kind, pool, u32::MAX, entries.len() as i32, [0; 4]);
            }
        }
        Ok(dynamics.count)
    }
}
