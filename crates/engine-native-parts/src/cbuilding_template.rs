
use engine_rva::Rva;
pub const SIZE: usize = 0x510;
pub const VTABLE_RVA: Rva = Rva(0x0286_1988);
pub const NULL_VTABLE_RVA: Rva = Rva(0x0286_1a70);
pub struct BuildingWeights {
    pub production: [usize; 4],
    pub forts: [usize; 2],
}

impl BuildingWeights {
    const fn at(first: usize) -> Self {
        Self {
            production: [first, first + 4, first + 8, first + 20],
            forts: [first + 12, first + 16],
        }
    }
}

pub const WEIGHTS: BuildingWeights = BuildingWeights::at(0x2f8);
pub const LINUX_WEIGHTS: BuildingWeights = BuildingWeights::at(0x2d0);
pub const WAR_OVERVIEW_PRODUCTION: [usize; 4] = WEIGHTS.production;

pub fn counts_as_war_factory(weights: [i32; 4]) -> bool {
    weights.into_iter().fold(0_i32, i32::wrapping_add) > 0
}
pub const TYPE_ID: usize = 0x08;
pub const LOOKUP_ENABLED_CANDIDATE: usize = 0x20;
pub const SCOPE: usize = 0x2bc;
pub const DATABASE_ORDINAL: usize = 0x2e0;
pub const MOVEMENT_FORT_WEIGHT: usize = WEIGHTS.forts[1];
pub const CONSTRUCTOR_RVA: Rva = Rva(0x0155_1060);
