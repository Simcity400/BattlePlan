
use engine_native_memory::{Memory, read};
use engine_native::ccountry;
use engine_native_parts::{cstrategic_region, modifier_accumulator};
use engine_sites::Rva;

const COUNTRY_REGION_MAP: usize = 0x4d8;
const MAP_SENTINEL: usize = 0x08;
const MAP_SIZE: usize = 0x10;
const MAP_BUCKETS: usize = 0x18;
const MAP_MASK: usize = 0x30;
const MAP_BUCKET_COUNT: usize = 0x38;
const NODE_STRIDE: usize = 0x20;
const NODE_VALUE: usize = 0x18;
const REGION_ACCUMULATOR: usize = 0x50;
const REGION_OBJECT_VTABLE_RVA: Rva = Rva(0x0286_44f0);
pub const SORTIE_EFFICIENCY_KEY: u32 = 0x11;

pub const GROUND_CREWS_ENABLE_RVA: Rva = Rva(0x0073_13f0);
pub const GROUND_CREWS_DISABLE_RVA: Rva = Rva(0x0073_0e80);
pub const GROUND_CREWS_CONSTRUCTOR_RVA: Rva = Rva(0x0071_3070);
const GROUND_CREWS_ENABLED: usize = 0x38;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Region {
    object: usize,
}

impl Region {
    pub fn object(self) -> usize {
        self.object
    }
    pub fn ground_crews(self, memory: &impl Memory) -> Option<u8> {
        read::<u8>(memory, self.object.checked_add(GROUND_CREWS_ENABLED)?)
            .map(|value| u8::from(value != 0))
    }
    pub fn efficiency(
        self,
        memory: &impl Memory,
    ) -> Result<engine_native_memory::modifier_cache::Value, &'static str> {
        let accumulator = self
            .object
            .checked_add(REGION_ACCUMULATOR)
            .ok_or("air modifier accumulator address overflow")?;
        modifier_accumulator::lookup_at(memory, accumulator, SORTIE_EFFICIENCY_KEY)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CountryMap {
    sentinel: usize,
    size: u64,
    buckets: usize,
    mask: u64,
}

pub fn country_map(
    memory: &impl Memory,
    base: usize,
    country: usize,
) -> Result<CountryMap, &'static str> {
    authenticate(
        memory,
        base,
        country,
        ccountry::VTABLE_RVA,
        "air modifier country identity invalid",
    )?;
    let map = country
        .checked_add(COUNTRY_REGION_MAP)
        .ok_or("air modifier map address overflow")?;
    let header = read::<[u8; 64]>(memory, map).ok_or("air modifier map header unreadable")?;
    let sentinel = word(&header, MAP_SENTINEL)?;
    let size = word(&header, MAP_SIZE)? as u64;
    let buckets = word(&header, MAP_BUCKETS)?;
    let mask = word(&header, MAP_MASK)? as u64;
    let bucket_count = word(&header, MAP_BUCKET_COUNT)? as u64;
    if sentinel == 0
        || buckets == 0
        || bucket_count == 0
        || !bucket_count.is_power_of_two()
        || mask != bucket_count - 1
    {
        return Err("air modifier map header invalid");
    }
    let links = read::<[u8; 16]>(memory, sentinel).ok_or("air modifier map sentinel unreadable")?;
    let sentinel_prev = word(&links, 0)?;
    let sentinel_next = word(&links, 8)?;
    if (size == 0 && (sentinel_prev != sentinel || sentinel_next != sentinel))
        || (size != 0 && (sentinel_prev == 0 || sentinel_next == 0))
    {
        return Err("air modifier map sentinel invalid");
    }
    Ok(CountryMap {
        sentinel,
        size,
        buckets,
        mask,
    })
}

impl CountryMap {
    pub fn visit(
        self,
        memory: &impl Memory,
        base: usize,
        mut each: impl FnMut(usize, u32, Region) -> Result<(), &'static str>,
    ) -> Result<(), &'static str> {
        let mut current = read::<u64>(
            memory,
            self.sentinel
                .checked_add(8)
                .ok_or("air modifier sentinel overflow")?,
        )
        .and_then(|value| usize::try_from(value).ok())
        .ok_or("air modifier sentinel unreadable")?;
        let mut previous = self.sentinel;
        for _ in 0..self.size {
            if current == 0 || current == self.sentinel {
                return Err("air modifier list ended before its count");
            }
            let node =
                read::<[u8; NODE_STRIDE]>(memory, current).ok_or("air modifier node unreadable")?;
            if word(&node, 0)? != previous {
                return Err("air modifier list backlink invalid");
            }
            let key = word(&node, 0x10)?;
            let value = word(&node, NODE_VALUE)?;
            let id = cstrategic_region::id(memory, base, key)?
                .ok_or("air modifier region key is null")?;
            authenticate(
                memory,
                base,
                value,
                REGION_OBJECT_VTABLE_RVA,
                "air modifier region object identity invalid",
            )?;
            each(key, id, Region { object: value })?;
            previous = current;
            current = word(&node, 8)?;
        }
        if current != self.sentinel {
            return Err("air modifier list exceeds its count");
        }
        Ok(())
    }

    pub fn lookup(
        self,
        memory: &impl Memory,
        base: usize,
        region: usize,
    ) -> Result<engine_native_memory::modifier_cache::Value, &'static str> {
        self.region(memory, base, region)?
            .map_or(Ok(engine_native_memory::modifier_cache::Value::default()), |object| {
                object.efficiency(memory)
            })
    }

    pub fn region(
        self,
        memory: &impl Memory,
        base: usize,
        region: usize,
    ) -> Result<Option<Region>, &'static str> {
        let Self {
            sentinel,
            size,
            buckets,
            mask,
        } = self;
        let secondary = region
            .checked_add(cstrategic_region::SECONDARY)
            .ok_or("air modifier region address overflow")?;
        let [mut primary, mut second] = [[0_u8; 8]; 2];
        let vtable = |rva: Rva| engine_sites::at(base, rva).map(|value| value as u64);
        if region == 0
            || memory.copy_scattered([region, secondary], &mut [&mut primary, &mut second]) != 2
            || Some(u64::from_le_bytes(primary)) != vtable(cstrategic_region::VTABLE_RVA)
        {
            return Err("air modifier region identity invalid");
        }
        if Some(u64::from_le_bytes(second)) != vtable(cstrategic_region::SECONDARY_VTABLE_RVA) {
            return Err("air modifier region secondary identity invalid");
        }
        let index = hash(region as u64) & mask;
        let bucket = buckets
            .checked_add(
                usize::try_from(index)
                    .ok()
                    .and_then(|i| i.checked_mul(16))
                    .ok_or("air modifier bucket address overflow")?,
            )
            .ok_or("air modifier bucket address overflow")?;
        let pair = read::<[u8; 16]>(memory, bucket).ok_or("air modifier bucket unreadable")?;
        let last = word(&pair, 0)?;
        let first = word(&pair, 8)?;
        if first == sentinel && last == sentinel {
            return Ok(None);
        }
        if size == 0 || first == 0 || last == 0 || first == sentinel || last == sentinel {
            return Err("air modifier bucket bounds invalid");
        }

        let mut current = first;
        let mut previous = None;
        let mut selected = None;
        for _ in 0..size {
            if current == 0 || current == sentinel {
                return Err("air modifier bucket ended before last node");
            }
            let node =
                read::<[u8; NODE_STRIDE]>(memory, current).ok_or("air modifier node unreadable")?;
            let prev = word(&node, 0)?;
            let next = word(&node, 8)?;
            let key = word(&node, 0x10)?;
            let value = word(&node, NODE_VALUE)?;
            if prev == 0
                || next == 0
                || prev == current
                || next == current
                || (hash(key as u64) & mask) != index
                || previous.is_some_and(|prior| prev != prior)
            {
                return Err("air modifier bucket node invalid");
            }
            if key == region {
                if value == 0 {
                    return Err("air modifier region value null");
                }
                if selected.replace(value).is_some() {
                    return Err("air modifier region key duplicated");
                }
            }
            if current == last {
                break;
            }
            previous = Some(current);
            current = next;
        }
        if current != last {
            return Err("air modifier bucket exceeds map size");
        }
        let Some(value) = selected else {
            return Ok(None);
        };
        authenticate(
            memory,
            base,
            value,
            REGION_OBJECT_VTABLE_RVA,
            "air modifier region object identity invalid",
        )?;
        Ok(Some(Region { object: value }))
    }
}

fn authenticate(
    memory: &impl Memory,
    base: usize,
    pointer: usize,
    vtable_rva: Rva,
    reason: &'static str,
) -> Result<(), &'static str> {
    if pointer == 0 {
        return Err(reason);
    }
    let expected = engine_sites::at(base, vtable_rva).ok_or(reason)?;
    if read::<u64>(memory, pointer) != Some(expected as u64) {
        return Err(reason);
    }
    Ok(())
}

fn word(bytes: &[u8], offset: usize) -> Result<usize, &'static str> {
    usize::try_from(u64::from_le_bytes(
        bytes[offset..offset + 8]
            .try_into()
            .map_err(|_| "air modifier field width invalid")?,
    ))
    .map_err(|_| "air modifier pointer outside address width")
}

fn hash(pointer: u64) -> u64 {
    pointer
        .to_le_bytes()
        .into_iter()
        .fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
            (hash ^ u64::from(byte)).wrapping_mul(0x100_0000_01b3)
        })
}
