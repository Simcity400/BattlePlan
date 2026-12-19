use super::super::{
    AIR_GRAPH_CHANNEL_DIGEST, AIR_GRAPH_CHANNELS, AIR_GRAPH_DISPLAYS, channel_text, invalid,
    leak_string, verify_digest,
};
use super::{elf, native_code, word};
use iced_x86::{Instruction, Mnemonic, OpKind, Register};
use std::{io, ops::Range};

const CHANNEL_LOOKUP: Range<usize> = 0x191833e..0x1918345;
const GRAPH_SCALE: Range<usize> = 0x1918bf2..0x1918bfa;
const DETECTION_PREFIX: Range<usize> = 0x1b0df45..0x1b0df52;
const COLOR_INITIALIZERS: Range<usize> = 0x191765f..0x1917a45;
const COLOR_CONSTRUCTOR: u32 = 0x2eea580;
const FIRST_COLOR: u64 = 0xc30;
const COLOR_STRIDE: u64 = 0x20;

fn literal(instruction: &Instruction, mnemonic: Mnemonic) -> io::Result<usize> {
    if instruction.mnemonic() != mnemonic || !instruction.is_ip_rel_memory_operand() {
        return Err(invalid("native air view literal load differs"));
    }
    usize::try_from(instruction.ip_rel_memory_address())
        .map_err(|_| invalid("invalid air view address"))
}

pub(super) fn channels(
    file: &[u8],
    layout: elf::CodeLayout,
) -> io::Result<[u32; AIR_GRAPH_DISPLAYS]> {
    let lookup = native_code(file, layout.range(CHANNEL_LOOKUP))?;
    let [load] = lookup.as_slice() else {
        return Err(invalid("native air graph channel lookup differs"));
    };
    let table = file
        .get(literal(load, Mnemonic::Lea)?..)
        .ok_or_else(|| invalid("missing native air graph channel table"))?;
    let mut channels = [0; AIR_GRAPH_DISPLAYS];
    for (index, channel) in channels.iter_mut().enumerate() {
        *channel = word(table, index * 4)?;
    }
    verify_digest(
        AIR_GRAPH_CHANNELS,
        channel_text(&channels).as_bytes(),
        AIR_GRAPH_CHANNEL_DIGEST,
    )?;
    Ok(channels)
}

pub(super) fn scale(file: &[u8], layout: elf::CodeLayout) -> io::Result<f32> {
    let code = native_code(file, layout.range(GRAPH_SCALE))?;
    let [load] = code.as_slice() else {
        return Err(invalid("native air graph scale load differs"));
    };
    let scale = f32::from_bits(word(file, literal(load, Mnemonic::Movss)?)?);
    if !scale.is_finite() || scale <= 0.0 {
        return Err(invalid("the air graph scale is not a positive number"));
    }
    Ok(scale)
}

pub(super) fn prefix(file: &[u8], layout: elf::CodeLayout) -> io::Result<&'static str> {
    let code = native_code(file, layout.range(DETECTION_PREFIX))?;
    let [load, length] = code.as_slice() else {
        return Err(invalid("native air detection prefix load differs"));
    };
    let start = literal(load, Mnemonic::Lea)?;
    if length.mnemonic() != Mnemonic::Mov
        || length.op0_register() != Register::R8D
        || length.op1_kind() != OpKind::Immediate32
    {
        return Err(invalid("native air detection prefix has no length"));
    }
    let bytes = file
        .get(start..)
        .ok_or_else(|| invalid("native air detection prefix is missing"))?;
    let end = length.immediate32() as usize;
    let text = bytes
        .get(..=end)
        .and_then(|text| text.strip_suffix(&[0]))
        .and_then(|text| std::str::from_utf8(text).ok())
        .filter(|text| !text.is_empty() && text.bytes().all(|b| b.is_ascii_graphic() || b == b' '))
        .ok_or_else(|| invalid("invalid native air detection prefix"))?;
    Ok(leak_string(text))
}

fn component(register: Register) -> io::Result<usize> {
    if !register.is_xmm() || register.number() >= 4 {
        return Err(invalid("unexpected register in air graph colour"));
    }
    Ok(register.number())
}

fn color_arguments(file: &[u8], arguments: &[Instruction]) -> io::Result<[f32; 4]> {
    let mut rgba = [f32::NAN; 4];
    for instruction in arguments {
        let destination = instruction.op0_register();
        let source = instruction.op1_register();
        rgba[component(destination)?] = match instruction.mnemonic() {
            Mnemonic::Movss => f32::from_bits(word(file, literal(instruction, Mnemonic::Movss)?)?),
            Mnemonic::Xorps if destination == source => 0.0,
            Mnemonic::Movaps => rgba[component(source)?],
            _ => return Err(invalid("unexpected air graph colour argument")),
        };
    }
    if !rgba.iter().all(|value| (0.0..=1.0).contains(value)) {
        return Err(invalid("unresolved or out of range air graph colour"));
    }
    Ok(rgba)
}

pub(super) fn colors(
    file: &[u8],
    layout: elf::CodeLayout,
) -> io::Result<[[f32; 4]; AIR_GRAPH_DISPLAYS]> {
    let code = native_code(file, layout.range(COLOR_INITIALIZERS))?;
    let (entries, rest) = code.as_chunks::<8>();
    if entries.len() != AIR_GRAPH_DISPLAYS || !rest.is_empty() {
        return Err(invalid("native air graph colour count differs"));
    }
    let mut colors = [[0.0; 4]; AIR_GRAPH_DISPLAYS];
    for (index, entry) in entries.iter().enumerate() {
        let [object, arguments @ .., call, load, store] = entry;
        if object.mnemonic() != Mnemonic::Lea
            || object.op0_register() != Register::RDI
            || call.mnemonic() != Mnemonic::Call
            || call.near_branch_target() != u64::from(layout.rva(COLOR_CONSTRUCTOR))
            || load.mnemonic() != Mnemonic::Movaps
            || load.memory_base() != Register::RBP
            || store.mnemonic() != Mnemonic::Movaps
            || store.memory_base() != Register::RBX
            || store.op1_register() != load.op0_register()
            || store.memory_displacement64() != FIRST_COLOR + index as u64 * COLOR_STRIDE
        {
            return Err(invalid("native air graph colour assignment differs"));
        }
        colors[index] = color_arguments(file, arguments)?;
    }
    Ok(colors)
}

#[test]
fn native_air_graph_registers_keep_their_channels_across_reordered_loads() {
    let mut file = vec![
        0xf3, 0x0f, 0x10, 0x0d, 14, 0, 0, 0, 0xf3, 0x0f, 0x10, 0x05, 10, 0, 0, 0, 0x0f, 0x57, 0xd2,
        0x0f, 0x28, 0xd9,
    ];
    file.extend_from_slice(&1.0_f32.to_le_bytes());
    file.extend_from_slice(&0.25_f32.to_le_bytes());
    let code = native_code(&file, 0..22).unwrap();
    assert_eq!(
        color_arguments(&file, &code).unwrap(),
        [0.25, 1.0, 0.0, 1.0]
    );
    assert!(color_arguments(&file, &code[1..]).is_err());
    assert!(color_arguments(&file[..29], &code).is_err());
}
