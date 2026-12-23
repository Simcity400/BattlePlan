use iced_x86::*;
use std::collections::BTreeSet;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Space {
    Legacy(u8),
    Vex(u8),
    Xop(u8),
    Evex(u8),
    Now,
}

pub const SPACES: [Space; 17] = [
    Space::Legacy(0), Space::Legacy(1), Space::Legacy(2), Space::Legacy(3),
    Space::Vex(1), Space::Vex(2), Space::Vex(3), Space::Xop(8), Space::Xop(9), Space::Xop(10),
    Space::Evex(1), Space::Evex(2), Space::Evex(3), Space::Evex(4), Space::Evex(5), Space::Evex(6), Space::Now,
];

impl Space {
    pub fn contexts(self) -> usize {
        match self {
            Space::Legacy(_) => 24,
            Space::Vex(_) | Space::Xop(_) => 16,
            Space::Evex(_) => 64,
            Space::Now => 1,
        }
    }
}

#[derive(Clone, Copy)]
pub struct Extra {
    pub vvvv: u8,
    pub aaa: u8,
    pub sib: u8,
    pub high: bool,
}

pub fn bytes(space: Space, context: usize, opcode: u8, modrm: u8, extra: Extra) -> (Vec<u8>, usize) {
    let mut out = Vec::new();
    let inverted = !extra.vvvv & 15;
    match space {
        Space::Legacy(map) => {
            if context & 1 != 0 { out.push(0x66); }
            match context / 2 % 3 { 1 => out.push(0xf3), 2 => out.push(0xf2), _ => {} }
            let (w, address) = legacy_bits(context);
            if address { out.insert(0, 0x67); }
            if w { out.push(0x48); }
            match map { 1 => out.push(0x0f), 2 => out.extend([0x0f, 0x38]), 3 => out.extend([0x0f, 0x3a]), _ => {} }
            out.push(opcode);
        }
        Space::Vex(map) | Space::Xop(map) => {
            out.push(if matches!(space, Space::Vex(_)) { 0xc4 } else { 0x8f });
            out.push(0xe0 | map);
            out.push((context as u8 >> 2 & 1) << 7 | inverted << 3 | (context as u8 >> 3 & 1) << 2 | context as u8 & 3);
            out.push(opcode);
        }
        Space::Evex(map) => {
            let c = context as u8;
            out.extend([0x62, (if extra.high { 0xe0 } else { 0xf0 }) | map, (c >> 2 & 1) << 7 | inverted << 3 | 4 | c & 3, (c >> 3 & 3) << 5 | (c >> 5 & 1) << 4 | 8 | extra.aaa, opcode]);
        }
        Space::Now => out.extend([0x0f, 0x0f]),
    }
    let end = out.len();
    out.push(modrm);
    if space == Space::Now {
        out.extend([opcode; 14]);
    } else {
        out.push(extra.sib);
        out.extend([0; 13]);
    }
    (out, end)
}

pub fn legacy_bits(context: usize) -> (bool, bool) {
    (context / 6 & 1 != 0, context / 12 & 1 != 0)
}

pub fn decode(bytes: &[u8]) -> Instruction {
    Decoder::with_ip(64, bytes, 0x1_4000_0000, DecoderOptions::NONE).decode()
}

pub fn is_escape(space: Space, opcode: u8, modrm: u8) -> bool {
    match space {
        Space::Legacy(0) => matches!(opcode, 0x0f | 0x26 | 0x2e | 0x36 | 0x3e | 0x40..=0x4f | 0x62 | 0x64..=0x67 | 0xc4 | 0xc5 | 0xf0 | 0xf2 | 0xf3) || opcode == 0x8f && modrm & 0x1f >= 8,
        Space::Legacy(1) => matches!(opcode, 0x0f | 0x38 | 0x3a),
        _ => false,
    }
}

pub fn code(space: Space, context: usize, opcode: u8, modrm: u8) -> Option<Code> {
    if is_escape(space, opcode, modrm) { return None; }
    let extras: &[Extra] = &[
        Extra { vvvv: 0, aaa: 0, sib: 0x38, high: false }, Extra { vvvv: 0, aaa: 1, sib: 0x38, high: false }, Extra { vvvv: 0, aaa: 1, sib: 0x00, high: false },
        Extra { vvvv: 3, aaa: 0, sib: 0x38, high: false }, Extra { vvvv: 4, aaa: 0, sib: 0x38, high: false }, Extra { vvvv: 5, aaa: 0, sib: 0x38, high: false }, Extra { vvvv: 3, aaa: 0, sib: 0x00, high: false },
        Extra { vvvv: 4, aaa: 0, sib: 0x00, high: false }, Extra { vvvv: 3, aaa: 1, sib: 0x38, high: false }, Extra { vvvv: 0, aaa: 0, sib: 0x38, high: true },
    ];
    let count = if matches!(space, Space::Legacy(_) | Space::Now) { 1 } else { extras.len() };
    let found: BTreeSet<Code> = extras[..count].iter().map(|&extra| decode(&bytes(space, context, opcode, modrm, extra).0).code()).filter(|&code| code != Code::INVALID).collect();
    assert!(found.len() <= 1, "{space:?} {context} {opcode:02x} {modrm:02x}: {found:?}");
    found.into_iter().next()
}
