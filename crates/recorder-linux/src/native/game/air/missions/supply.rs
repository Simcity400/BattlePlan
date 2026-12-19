use super::{
    AirGroundCrewRow, Array, BTreeMap, Block, Game, Result, Rva, cgame_state, creference_registry,
    words,
};
use crate::native::game::{air, read_blocks};
use engine_native::{
    ccountry::{self, MovementRelation},
    ccountry_supply_system::COMPANION,
};
use engine_native_memory::{Memory, country_identity::Country};
use replay_data::rows::AirSupplySummary;

const VERY_LOW: Rva = Rva(0x45b4d88);
const LOW: Rva = Rva(0x45b4d98);
const VERY_LOW_TYPE: Rva = Rva(0x446bb80);
const LOW_TYPE: Rva = Rva(0x446bbb8);
const CONSUMERS: usize = 0x1a8;
const CONSUMER_STRIDE: usize = 0x10;
const CONSUMER_HANDLE: usize = 8;
const PROVINCE: usize = 0x14;
const KIND: usize = 0x18;
const ASKED: usize = 0x28;
const RATIO: usize = 0x30;
const AIR_DROPS: usize = 0x48;
const ORIGINS: usize = 0x50;
const ORIGIN_STRIDE: usize = 0x30;
const ORIGIN_SUPPLY: usize = 0x18;
const FROM_STATE: usize = 0x68;
const DIVISION_COUNTRY: usize = 0x1d0;
const UNIT_COUNTRY: usize = 0x1c8;
const OTHER_COUNTRY: usize = 0xa8;
const AIR_BASE: usize = 0xa8;
const AIR_COUNTRY: usize = 0xb0;
const CONTROLLER: usize = 0x1a8;
const ACCESS_COUNTRIES: usize = 0x13d0;
const OFFERED_ACCESS: usize = 0x2b8;

type Consumer = Block<{ FROM_STATE + 8 }>;
type Summaries = BTreeMap<u32, AirSupplySummary>;
pub(super) type Rows = BTreeMap<u32, BTreeMap<u32, AirGroundCrewRow>>;

const EMPTY: AirSupplySummary = AirSupplySummary {
    severity: 2,
    needed: 0,
    supplied: 0,
    deficit: 0,
};

struct Supply<'a> {
    game: &'a Game,
    state: usize,
    countries: Array,
    links: Array,
    provinces: Array,
    regions: Array,
    very_low: i64,
    low: i64,
}

pub(super) fn capture(
    game: &Game,
    state: usize,
    countries: Array,
    regions: Array,
    roster: &[Country],
) -> Result<Rows> {
    let threshold = |site, class| {
        let address = game.site(site)?;
        game.check(
            address + 8,
            class,
            "native air supply threshold type mismatch",
        )?;
        game.field(address, 0)
    };
    let supply = Supply {
        game,
        state,
        countries,
        links: game.array(state, cgame_state::COUNTRY_LINKS, 4)?,
        provinces: game.array(state, cgame_state::PROVINCES, 8)?,
        regions,
        very_low: threshold(VERY_LOW, VERY_LOW_TYPE)?,
        low: threshold(LOW, LOW_TYPE)?,
    };
    let mut output = Rows::new();
    let root = game.supply_root(state)?;
    for (country, system) in game.supply_systems(state, root, roster)? {
        let slot = country.canonical_slot;
        if game.air_slot(supply.links, country.id)? != slot {
            return Err("native air supply country identity mismatch");
        }
        // A country marker certifies a complete walk. A failed walk must not
        // turn absent regions into measured zeroes for this country.
        let Ok(mut summaries) = supply.country(country, system.pointer(COMPANION)?) else {
            continue;
        };
        summaries.insert(u32::MAX, EMPTY);
        let rows = output.entry(slot).or_default();
        for (region, summary) in summaries {
            let mut row = AirGroundCrewRow::without_supply(slot, region, None);
            row.set_supply(Some(summary));
            rows.insert(region, row);
        }
    }
    Ok(output)
}

impl Supply<'_> {
    fn linked_country(&self, raw: u32) -> Result<Country> {
        let canonical_slot = self.game.air_slot(self.links, raw)?;
        let pointer = self.game.air_country(self.countries, canonical_slot)?;
        let id = self.game.field(pointer, ccountry::ID)?;
        if canonical_slot == 0 || self.game.air_slot(self.links, id)? != canonical_slot {
            return Err("invalid native air supply country alias");
        }
        Ok(Country {
            pointer,
            canonical_slot,
            id,
        })
    }

    fn country(&self, country: Country, companion: usize) -> Result<Summaries> {
        let game = self.game;
        let members = game.array(companion, CONSUMERS, CONSUMER_STRIDE)?;
        let mut rows = Summaries::new();
        let mut page = [0; 4096];
        let mut pointers = Vec::new();
        for first in (0..members.count).step_by(page.len() / CONSUMER_STRIDE) {
            let size = page
                .len()
                .min((members.count - first) as usize * CONSUMER_STRIDE);
            let start = members
                .element(first, CONSUMER_STRIDE)
                .ok_or("native air supply membership missing")?;
            if !game.copy(start, &mut page[..size]) {
                return Err("native air supply membership unreadable");
            }
            pointers.clear();
            for entry in page[..size].chunks_exact(CONSUMER_STRIDE) {
                let handle = u64::from_le_bytes(entry[..8].try_into().unwrap());
                let pointer = creference_registry::resolve_linux(game, &game.image, handle)?;
                pointers.push(pointer.unwrap_or_default());
            }
            read_blocks(game.pid, &pointers, |index, pointer, body: Consumer| {
                let start = index * CONSUMER_STRIDE;
                if body.field::<u64>(CONSUMER_HANDLE)?.to_le_bytes() != page[start..start + 8] {
                    return Err("native air supply consumer identity mismatch");
                }
                self.consumer(country, pointer, body, &mut rows)
            })?;
        }
        if members != game.array(companion, CONSUMERS, CONSUMER_STRIDE)? {
            return Err("native air supply membership changed");
        }
        Ok(rows)
    }

    fn consumer(
        &self,
        country: Country,
        pointer: usize,
        body: Consumer,
        rows: &mut Summaries,
    ) -> Result<()> {
        let game = self.game;
        let province = body.field::<u32>(PROVINCE)?;
        let mut needed = body
            .field::<i64>(ASKED)?
            .wrapping_sub(body.field(FROM_STATE)?);
        let origins = Array::from_header(body.field(ORIGINS)?, ORIGIN_STRIDE)
            .ok_or("native supply consumer origin list invalid")?;
        for index in 0..origins.count {
            let origin = origins
                .element(index, ORIGIN_STRIDE)
                .ok_or("native supply origin missing")?;
            needed = needed.wrapping_sub(game.field(origin, ORIGIN_SUPPLY)?);
        }
        if province == 0 || needed == 0 {
            return Ok(());
        }
        let region = game.pointer(self.province(province)?, air::PROVINCE_REGION)?;
        let Some(region) = game.mission_region(region, self.regions)? else {
            return Ok(());
        };
        let owner = match body.field::<u8>(KIND)? {
            0 => game.field(pointer, DIVISION_COUNTRY)?,
            1 | 3 => game.field(pointer, UNIT_COUNTRY)?,
            2 => self.base_owner(pointer)?,
            4 => game.field(pointer, OTHER_COUNTRY)?,
            _ => return Ok(()),
        };
        if owner != country.id
            && (owner == 0 || self.linked_country(owner)?.canonical_slot != country.canonical_slot)
        {
            return Ok(());
        }
        let ratio = body.field::<i64>(RATIO)?;
        let supplied = body.field::<i64>(AIR_DROPS)?;
        let row = rows.entry(region).or_insert(EMPTY);
        row.needed = row.needed.wrapping_add(needed);
        row.supplied = row.supplied.wrapping_add(supplied);
        if ratio < 100_000 {
            row.deficit = row.deficit.wrapping_add(needed.wrapping_sub(supplied));
        }
        row.severity = row.severity.min(if ratio < self.very_low {
            0
        } else if ratio < self.low {
            1
        } else {
            2
        });
        Ok(())
    }

    fn province(&self, id: u32) -> Result<usize> {
        let slot = self
            .provinces
            .element(id, 8)
            .ok_or("native air supply province missing")?;
        self.game.pointer(slot, 0)
    }

    fn base_owner(&self, consumer: usize) -> Result<u32> {
        let game = self.game;
        let owner = game.field(consumer, AIR_COUNTRY)?;
        let handle = game.field(consumer, AIR_BASE)?;
        let Some(pointer) = creference_registry::resolve_linux(game, &game.image, handle)? else {
            return Ok(owner);
        };
        let states = game.array(self.state, cgame_state::STATES, 8)?;
        let base = game.air_base(pointer, states, self.provinces)?;
        if base.id != handle {
            return Err("native air supply base identity mismatch");
        }
        if creference_registry::resolve_linux(game, &game.image, base.host)?.is_some() {
            return Ok(owner);
        }
        let id = match base.province {
            Some(id) => id,
            None => {
                let manager = game.pointer(self.state, air::AIR_MANAGER)?;
                let state = base.state.ok_or("native air supply base state missing")?;
                game.first_province(manager, state, base.kind, self.provinces)?
                    .ok_or("native air supply base province missing")?
            }
        };
        let controller = game.field::<u32>(self.province(id)?, CONTROLLER)?;
        if (controller as i32) <= 0
            || game.movement_relation(self.state, self.links, owner, controller)?
                == MovementRelation::Friendly
        {
            return Ok(owner);
        }
        let holder = self.linked_country(controller)?;
        let target = self.linked_country(owner)?;
        for raw in words(game, game.array(holder.pointer, ACCESS_COUNTRIES, 4)?)? {
            if raw == owner
                || (raw != 0 && self.linked_country(raw)?.canonical_slot == target.canonical_slot)
            {
                return Ok(controller);
            }
        }
        let status = game.movement_relation_pointer(self.state, self.links, controller, owner)?;
        if game.field::<u64>(status, OFFERED_ACCESS)? != 0 {
            Ok(controller)
        } else {
            Ok(owner)
        }
    }
}
