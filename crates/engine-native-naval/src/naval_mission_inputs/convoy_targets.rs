use engine_native_memory::{Memory, read};
use engine_allocation as allocation;
use engine_native_parts::{cconvoys, equipment_entry};
use engine_native::{
    ccountry,
    cequipment_variant::pool as cequipment_variant_pool,
};

const TRADE_COUNTRY: usize = 0x18;
const TRADE_CONVOYS: usize = 0x28;
const TRANSPORT_COUNTRY: usize = 0x58;
const TRANSPORT_INVASION: usize = 0x5c;
const TRANSPORT_CONVOYS: usize = 0x90;
const SURFACE_DETECTION: usize = 0x198;
const SUB_DETECTION: usize = 0x1a0;
const SURFACE_VISIBILITY: usize = 0x1a8;
const MAXIMUM_SPEED: usize = 0x208;
const SOURCE_SPEED: usize = 0x1a8;
const SOURCE_TERRAIN_CLASS: usize = 8;

#[derive(Default, Debug, Clone, Copy, PartialEq, Eq)]
pub struct SourceSpeed {
    pub base: Option<i64>,
    pub terrain_class: Option<i32>,
}

pub fn read_source_speed(memory: &impl Memory, stats: Option<usize>) -> SourceSpeed {
    SourceSpeed {
        base: stats.and_then(|pointer| word(memory, pointer, SOURCE_SPEED)),
        terrain_class: stats.and_then(|pointer| word(memory, pointer, SOURCE_TERRAIN_CLASS)),
    }
}

#[derive(Default, Debug, Clone, Copy, PartialEq, Eq)]
pub struct TargetOperands {
    pub country: Option<u32>,
    pub convoys: Option<i32>,
    pub invasion: Option<u8>,
}

pub(super) fn target(
    memory: &impl Memory,
    resolved: [Result<Option<usize>, &'static str>; 2],
) -> TargetOperands {
    match resolved[0] {
        Ok(Some(pointer)) => TargetOperands {
            country: word(memory, pointer, TRADE_COUNTRY),
            convoys: word(memory, pointer, TRADE_CONVOYS),
            invasion: None,
        },
        Ok(None) => match resolved[1] {
            Ok(Some(pointer)) => TargetOperands {
                country: word(memory, pointer, TRANSPORT_COUNTRY),
                convoys: word(memory, pointer, TRANSPORT_CONVOYS),
                invasion: word(memory, pointer, TRANSPORT_INVASION),
            },
            _ => TargetOperands::default(),
        },
        Err(_) => TargetOperands::default(),
    }
}

#[derive(Default, Debug, Clone, Copy, PartialEq, Eq)]
pub struct ConvoyDesign {
    pub variant: Option<u64>,
    pub surface_detection: Option<i64>,
    pub sub_detection: Option<i64>,
    pub visibility: Option<i64>,
    pub maximum_speed: Option<i64>,
}

#[derive(Default)]
pub struct ConvoyDesigns {
    rows: Vec<(u32, ConvoyDesign)>,
}
impl ConvoyDesigns {
    pub fn clear(&mut self) {
        self.rows.clear();
    }
    pub fn allocated_bytes(&self) -> usize {
        self.rows.capacity() * size_of::<(u32, ConvoyDesign)>()
    }
    pub fn read<M: Memory>(
        &mut self,
        memory: &M,
        base: usize,
        countries: &ccountry::Reader<'_, M>,
        raw: u32,
    ) -> ConvoyDesign {
        let country = if raw == 0 {
            countries.reserved()
        } else {
            match countries.link(raw) {
                Ok(None) => countries.reserved(),
                Ok(Some(_)) => countries.resolve(raw),
                Err(reason) => Err(reason),
            }
        };
        let Ok(country) = country else {
            return ConvoyDesign::default();
        };
        let index = match self
            .rows
            .binary_search_by_key(&country.canonical_slot, |row| row.0)
        {
            Ok(index) => return self.rows[index].1,
            Err(index) => index,
        };
        if allocation::reserve(&mut self.rows, 1).is_err() {
            return ConvoyDesign::default();
        }
        let design = first_design(memory, base, country).unwrap_or_default();
        self.rows.insert(index, (country.canonical_slot, design));
        design
    }
}

fn first_design(
    memory: &impl Memory,
    base: usize,
    country: engine_native_memory::country_identity::Country,
) -> Result<ConvoyDesign, &'static str> {
    let convoy = country
        .pointer
        .checked_add(ccountry::CONVOY_STATE)
        .ok_or("convoy target country address overflow")?;
    if read::<u64>(memory, convoy)
        != engine_sites::at(base, cconvoys::VTABLE_RVA).map(|pointer| pointer as u64)
    {
        return Err("convoy target country embedded convoy identity mismatch");
    }
    if word::<u32>(memory, convoy, cconvoys::COUNTRY) != Some(country.id) {
        return Err("convoy target country embedded convoy owner mismatch");
    }
    let pool = convoy
        .checked_add(cconvoys::EQUIPMENT_POOL)
        .ok_or("convoy target equipment pool address overflow")?;
    let entries = cequipment_variant_pool::entries(memory, base, pool)?;
    for index in 0..entries.count {
        let at = entries
            .element(index, equipment_entry::STRIDE)
            .ok_or("convoy target equipment entry address overflow")?;
        let bytes = read::<[u8; equipment_entry::STRIDE]>(memory, at)
            .ok_or("convoy target equipment entry unreadable")?;
        let amount = i64::from_le_bytes(bytes[8..].try_into().unwrap());
        if amount == 0 {
            continue;
        }
        let pointer = usize::try_from(u64::from_le_bytes(bytes[..8].try_into().unwrap()))
            .map_err(|_| "convoy target variant pointer overflow")?;
        let variant = engine_native_parts::equipment_variant_identity::identity(memory, base, pointer)?;
        return Ok(ConvoyDesign {
            variant: Some(variant),
            surface_detection: word(memory, pointer, SURFACE_DETECTION),
            sub_detection: word(memory, pointer, SUB_DETECTION),
            visibility: word(memory, pointer, SURFACE_VISIBILITY),
            maximum_speed: word(memory, pointer, MAXIMUM_SPEED),
        });
    }
    Ok(ConvoyDesign {
        variant: Some(0),
        ..Default::default()
    })
}

fn word<T: engine_native_memory::memory::Raw>(memory: &impl Memory, pointer: usize, offset: usize) -> Option<T> {
    pointer
        .checked_add(offset)
        .filter(|_| pointer != 0)
        .and_then(|at| read(memory, at))
}
