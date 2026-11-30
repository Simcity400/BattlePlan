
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
    pub pad: [f32; 3],
}

const _: () = assert!(std::mem::size_of::<SlotRecord>() == 32);

impl PartialEq for SlotRecord {
    fn eq(&self, other: &Self) -> bool {
        bytemuck::bytes_of(self) == bytemuck::bytes_of(other)
    }
}

impl SlotRecord {
    pub const IDENTITY: SlotRecord =
        SlotRecord { translate: [0.0, 0.0], scale: [1.0, 1.0], opacity: 1.0, pad: [0.0; 3] };
}
