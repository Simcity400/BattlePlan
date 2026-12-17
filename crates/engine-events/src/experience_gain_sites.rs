
use engine_native_memory::{Memory, read};
use engine_native::ccountry;
use crate::ccountry_experience_status as status;
use engine_sites::Rva;

pub struct Site {
    pub rva: Rva,
    pub branch: usize,
    pub air_argument: bool,
}

pub const SITES: [Site; 6] = [
    Site {
        rva: Rva(0x13363bf),
        branch: 0,
        air_argument: false,
    },
    Site {
        rva: Rva(0x133664a),
        branch: 1,
        air_argument: false,
    },
    Site {
        rva: Rva(0x1336246),
        branch: 2,
        air_argument: true,
    },
    Site {
        rva: Rva(0x1337f60),
        branch: 0,
        air_argument: false,
    },
    Site {
        rva: Rva(0x133805f),
        branch: 1,
        air_argument: false,
    },
    Site {
        rva: Rva(0x1338152),
        branch: 2,
        air_argument: false,
    },
];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Owner {
    pub pointer: usize,
    pub country: u32,
}

pub fn owner(
    memory: &impl Memory,
    base: usize,
    pointer: usize,
) -> Result<(Owner, u32), &'static str> {
    let mut header = [0; 16];
    if pointer == 0 || !memory.copy(pointer, &mut header) {
        return Err("experience gain status header unreadable");
    }
    if Some(u64::from_le_bytes(header[..8].try_into().unwrap()) as usize)
        != engine_sites::at(base, status::VTABLE_RVA)
    {
        return Err("experience gain status vtable mismatch");
    }
    let country = usize::try_from(u64::from_le_bytes(header[8..].try_into().unwrap()))
        .map_err(|_| "experience gain owner pointer overflow")?;
    let mut identity = [0; 16];
    if country == 0 || !memory.copy(country, &mut identity) {
        return Err("experience gain owner identity unreadable");
    }
    if Some(u64::from_le_bytes(identity[..8].try_into().unwrap()) as usize)
        != engine_sites::at(base, ccountry::VTABLE_RVA)
    {
        return Err("experience gain owner vtable mismatch");
    }
    let id = u32::from_le_bytes(identity[8..12].try_into().unwrap());
    if id == 0
        || country
            .checked_add(ccountry::EXPERIENCE_STATUS)
            .and_then(|at| read::<u64>(memory, at))
            != Some(pointer as u64)
    {
        return Err("experience gain owner backlink mismatch");
    }
    Ok((
        Owner {
            pointer: country,
            country: id,
        },
        id,
    ))
}
