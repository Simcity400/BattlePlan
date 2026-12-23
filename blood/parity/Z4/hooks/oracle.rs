//! Runs the tap generator of the Rust collector, unchanged, so that the Blood one can be compared with it.
//! `hooks.py` cuts the functions out of `tap.rs`; the two below repeat what `Tap::new` does around them.
#![allow(dead_code, clippy::all)]
use std::slice;

const PAGE_BYTES: usize = 4096;
const UNWIND_OFFSET: usize = 512;
const LEAF_UNWIND_OFFSET: usize = 544;
const COMPLETION_UNWIND_OFFSET: usize = 552;
const TABLE_OFFSET: usize = 560;

include!(env!("TAP_FUNCTIONS"));

fn put(page: &mut [u8], at: usize, bytes: &[u8]) { page[at..at + bytes.len()].copy_from_slice(bytes); }

fn build(at: usize, observer: usize, tag: usize, site: usize, sentinel: &[u8; 16], page: &mut [u8]) -> Result<u32, String> {
    let instructions = instruction_span(sentinel)?;
    let store_target = rip_store_target(site, &sentinel[..instructions])?;
    let copied = if has_jump_tail(sentinel) { if sentinel[0] == 0x44 { 4 } else { 3 } } else { instructions };
    let mut bridge = bridge_code(observer, tag, &sentinel[..copied]);
    if let Some(target) = store_target {
        relocate_rip_store(&mut bridge.code[bridge.continuation..bridge.completion], at + bridge.continuation, target)?;
    }
    put(&mut bridge.code, bridge.continuation - 8, &(at as u64 + bridge.continuation as u64).to_le_bytes());
    put(page, 0, &bridge.code);
    put(page, UNWIND_OFFSET, &bridge.unwind);
    put(page, LEAF_UNWIND_OFFSET, &[1, 0, 0, 0]);
    put(page, COMPLETION_UNWIND_OFFSET, &[1, 1, 1, 0, 1, 2, 0, 0]);
    let mut entries = vec![
        (0, bridge.continuation, UNWIND_OFFSET),
        (bridge.continuation, bridge.completion, LEAF_UNWIND_OFFSET),
        (bridge.completion, bridge.returning, COMPLETION_UNWIND_OFFSET),
        (bridge.returning, bridge.code.len(), LEAF_UNWIND_OFFSET),
    ];
    if bridge.continuation == bridge.completion { entries.remove(1); }
    for (index, (begin, end, unwind)) in entries.iter().enumerate() {
        for (field, value) in [begin, end, unwind].into_iter().enumerate() {
            put(page, TABLE_OFFSET + index * 12 + field * 4, &(*value as u32).to_le_bytes());
        }
    }
    Ok(entries.len() as u32)
}

fn patch(sentinel: &[u8; 16], distance: i32) -> Result<([u8; 16], usize), String> {
    let instructions = instruction_span(sentinel)?;
    let mut patch = [0; 16];
    patch[0] = 0xe8;
    patch[1..5].copy_from_slice(&distance.to_le_bytes());
    if instructions != 0 {
        patch[5..instructions].fill(0x90);
        return Ok((patch, instructions));
    }
    patch[5..10].copy_from_slice(&sentinel[..5]);
    patch[10] = 0xe9;
    let displacement = i32::from_le_bytes(sentinel[6..10].try_into().unwrap()).checked_sub(5).ok_or("tap epilogue displacement overflow")?;
    patch[11..15].copy_from_slice(&displacement.to_le_bytes());
    Ok((patch, 15))
}

/// The replaced span, 0 for an epilogue, or -1 when the tap refuses.
#[unsafe(no_mangle)]
pub extern "C" fn oracle_span(code: *const [u8; 16]) -> i32 {
    instruction_span(unsafe { &*code }).map_or(-1, |span| span as i32)
}

/// Fills one page and answers the number of its unwind functions, or 0 when the tap refuses.
#[unsafe(no_mangle)]
pub extern "C" fn oracle_page(at: usize, observer: usize, tag: usize, site: usize, code: *const [u8; 16], page: *mut u8) -> u32 {
    build(at, observer, tag, site, unsafe { &*code }, unsafe { slice::from_raw_parts_mut(page, PAGE_BYTES) }).unwrap_or(0)
}

/// Fills the changed bytes and answers how many there are, or 0 when the tap refuses.
#[unsafe(no_mangle)]
pub extern "C" fn oracle_patch(code: *const [u8; 16], distance: i32, out: *mut [u8; 16]) -> usize {
    let Ok((bytes, len)) = patch(unsafe { &*code }, distance) else { return 0 };
    unsafe { *out = bytes };
    len
}
