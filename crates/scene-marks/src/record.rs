
use bytemuck::{Pod, Zeroable};

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable)]
pub struct Record {
    pub a: [f32; 4],
    pub f: [f32; 4],
    pub b: [f32; 4],
    pub color: u32,
    pub color2: u32,
    pub kind: u8,
    pub flags: u8,
    pub slot: u16,
    pub clip: u16,
    pub widget: u16,
}

const _: () = assert!(std::mem::size_of::<Record>() == 64);

impl PartialEq for Record {
    fn eq(&self, other: &Self) -> bool {
        bytemuck::bytes_of(self) == bytemuck::bytes_of(other)
    }
}

pub mod kind {
    pub const RECT: u8 = 0;
    pub const GLYPH: u8 = 1;
    pub const ART: u8 = 2;
    pub const CAPSULE: u8 = 3;
    pub const TRAPEZOID: u8 = 4;
    pub const SECTOR: u8 = 5;
    pub const HATCH: u8 = 6;
    pub const SHADOW: u8 = 7;
    pub const GLASS: u8 = 8;
    pub const BAND: u8 = 9;
}

pub mod glass {
    pub const MATERIAL: u32 = 1 << 31;
    pub const SOLID: u32 = 1 << 23;
    pub const GRAIN_STEPS: f32 = 16.0;

    pub fn pack(window: [f32; 2], rim: f32, solid: bool, grain: f32) -> u32 {
        let unit = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u32;
        let rim = (rim.clamp(0.0, 1.0) * 127.0).round() as u32;
        let grain = (grain * GRAIN_STEPS).round().clamp(0.0, 63.0) as u32;
        MATERIAL | unit(window[0]) | unit(window[1]) << 8 | rim << 16 | if solid { SOLID } else { 0 } | grain << 24
    }

    pub fn is_material(packed: u32) -> bool {
        packed & MATERIAL != 0
    }
}

pub mod flag {
    pub const TWO_STATE: u8 = 1;
    pub const GRADIENT: u8 = 2;
    pub const GRADIENT_HORIZONTAL: u8 = 4;
    pub const RAMP: u8 = 8;
    pub const SQUARE_TOP_LEFT: u8 = 16;
    pub const SQUARE_TOP_RIGHT: u8 = 32;
    pub const SQUARE_BOTTOM_RIGHT: u8 = 64;
    pub const SQUARE_BOTTOM_LEFT: u8 = 128;
    pub const TILED: u8 = SQUARE_TOP_LEFT;
    pub const HATCHED: u8 = GRADIENT;
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable)]
pub struct SlotRecord {
    pub translate: [f32; 2],
    pub scale: [f32; 2],
    pub opacity: f32,
    pub wave: [f32; 2],
    pub phase: f32,
}

const _: () = assert!(std::mem::size_of::<SlotRecord>() == 32);

impl PartialEq for SlotRecord {
    fn eq(&self, other: &Self) -> bool {
        bytemuck::bytes_of(self) == bytemuck::bytes_of(other)
    }
}

impl SlotRecord {
    pub const IDENTITY: SlotRecord =
        SlotRecord { translate: [0.0, 0.0], scale: [1.0, 1.0], opacity: 1.0, wave: [0.0, 0.0], phase: 0.0 };

    pub fn wave(&self) -> Option<crate::Wave> {
        (self.wave[1] > 0.0).then_some(crate::Wave { low: self.wave[0], period: self.wave[1], phase: self.phase })
    }

    pub fn opacity_at(&self, clock: f32) -> f32 {
        self.wave().map_or(self.opacity, |w| w.at(self.opacity, clock))
    }
}
