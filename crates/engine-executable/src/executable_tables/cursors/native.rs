use super::{CursorSlot, invalid};
use crate::executable_tables::elf;
use iced_x86::{Decoder, DecoderOptions, Mnemonic, OpKind, Register};
use std::{io, ops::Range};

const BUILDER: Range<usize> = 0x2030ea4..0x2031ff0;
const PUSH_PATH: u64 = 0x6d6840;
const LOADER_BOUND: Range<usize> = 0x312b149..0x312b14d;

pub(super) fn slots(file: &[u8], layout: elf::CodeLayout) -> io::Result<Vec<CursorSlot>> {
    let Some(&[0x49, 0x83, 0xfc, capacity]) = file.get(layout.range(LOADER_BOUND)) else {
        return Err(invalid("native cursor loader has no verified slot count"));
    };
    let paths = paths(file, layout.range(BUILDER))?;
    if paths.len() != usize::from(capacity) {
        return Err(invalid(
            "native cursor path count differs from loader capacity",
        ));
    }
    Ok(paths)
}

fn paths(file: &[u8], builder: Range<usize>) -> io::Result<Vec<CursorSlot>> {
    let code = file
        .get(builder.clone())
        .ok_or_else(|| invalid("native cursor builder is missing"))?;
    let mut paths = Vec::new();
    let mut length = None;
    let mut source = None;
    let mut instructions = Decoder::with_ip(64, code, builder.start as u64, DecoderOptions::NONE)
        .into_iter()
        .peekable();
    while let Some(instruction) = instructions.next() {
        match instruction.mnemonic() {
            Mnemonic::Mov
                if instruction.op0_register() == Register::EDI
                    && instruction.op1_kind() == OpKind::Immediate32 =>
            {
                length = instruction.immediate32().checked_sub(1);
            }
            Mnemonic::Movups
                if instruction.is_ip_rel_memory_operand()
                    && instruction.op0_register() == Register::XMM0
                    && instructions.peek().is_some_and(|store| {
                        store.mnemonic() == Mnemonic::Movups
                            && store.memory_base() == Register::RAX
                            && store.memory_displacement64() == 0
                            && store.op1_register() == Register::XMM0
                    }) =>
            {
                source = Some(instruction.ip_rel_memory_address() as usize);
            }
            Mnemonic::Call
                if instruction.op0_kind() == OpKind::NearBranch64
                    && instruction.near_branch_target() == PUSH_PATH =>
            {
                let (Some(start), Some(size)) = (source.take(), length.take()) else {
                    return Err(invalid("native cursor push has no verified path"));
                };
                let path = file
                    .get(start..)
                    .and_then(|bytes| bytes.get(..=size as usize))
                    .and_then(|bytes| bytes.strip_suffix(&[0]))
                    .ok_or_else(|| {
                        invalid("native cursor path length disagrees with its literal")
                    })?;
                paths.push(CursorSlot::from_bytes(path.to_vec()));
            }
            _ => {}
        }
    }
    Ok(paths)
}

#[test]
fn native_cursor_pushes_preserve_order_and_repeated_paths() {
    let mut image = b"gfx/cursors/first.png\0gfx/cursors/other.png\0".to_vec();
    let builder = image.len();
    for source in [22_i32, 0, 22] {
        image.extend([0xbf, 22, 0, 0, 0, 0x0f, 0x10, 0x05]);
        image.extend((source - image.len() as i32 - 4).to_le_bytes());
        image.extend([0x0f, 0x11, 0x00, 0xe8]);
        image.extend((PUSH_PATH as i32 - image.len() as i32 - 4).to_le_bytes());
    }
    let code = builder..image.len();
    let first = CursorSlot::Path("gfx/cursors/first.png".to_owned());
    let other = CursorSlot::Path("gfx/cursors/other.png".to_owned());
    assert_eq!(
        paths(&image, code.clone()).unwrap(),
        [other.clone(), first, other]
    );
    image[builder + 1] -= 1;
    assert!(paths(&image, code).is_err());
}
