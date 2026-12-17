
use engine_sites::Rva;
pub const VTABLE_RVA: Rva = Rva(0x029f_b128);
pub const TRAIT_DATA: usize = 0x30;
pub const TRAIT_CAPACITY: usize = 0x38;
pub const TRAIT_COUNT: usize = 0x3c;
pub const SKILLS: usize = 0x110;
pub const SKILL_COUNT: usize = 0x11c;
pub const TRAIT_VTABLE_RVA: Rva = Rva(0x0279_9590);
pub const TRAIT_TOKEN: usize = 0x08;
pub const VISIBILITY_TEMPLATE: usize = 0x128;
pub const TEMPLATE_VTABLE_RVA: Rva = Rva(0x027e_3720);
pub const TEMPLATE_VISIBLE: usize = 0x60;
pub const VISIBLE_VTABLE_RVA: Rva = Rva(0x0279_64c8);
const VISIBLE_CHILDREN: usize = 0x08;
const VISIBLE_SOURCE: usize = 0x2c;
const VISIBLE_HAS_SOURCE: usize = 0x34;
const SOURCE_FILES_RVA: Rva = Rva(0x0369_19e0);

#[expect(
    clippy::type_complexity,
    reason = "Retain visibility status and the independently optional filename span and source line."
)]
pub fn visibility(
    memory: &impl engine_native_memory::Memory,
    base: usize,
    scientist: usize,
    names: &mut engine_native_memory::walk::Buffer<'_, u8>,
    used: &mut usize,
) -> Result<(u8, Option<(usize, usize, u32)>), &'static str> {
    use engine_native_memory::read;
    let at = |p: usize, n: usize| {
        p.checked_add(n)
            .ok_or("scientist visibility address overflow")
    };
    let word = |p| {
        read::<u64>(memory, p)
            .and_then(|n| usize::try_from(n).ok())
            .ok_or("scientist visibility pointer unreadable")
    };
    let template = word(at(scientist, VISIBILITY_TEMPLATE)?)?;
    if template == 0 {
        return Ok((0, None));
    }
    let template_vtable = engine_sites::at(base, TEMPLATE_VTABLE_RVA)
        .ok_or("scientist retained template identity mismatch")?;
    if read::<u64>(memory, template) != Some(template_vtable as u64) {
        return Err("scientist retained template identity mismatch");
    }
    visible_origin(memory, base, at(template, TEMPLATE_VISIBLE)?, names, used)
}

#[expect(
    clippy::type_complexity,
    reason = "Retain visibility status and the independently optional filename span and source line."
)]
pub fn visible_origin(
    memory: &impl engine_native_memory::Memory,
    base: usize,
    visible: usize,
    names: &mut engine_native_memory::walk::Buffer<'_, u8>,
    used: &mut usize,
) -> Result<(u8, Option<(usize, usize, u32)>), &'static str> {
    use engine_native_memory::{cpdx_array::Array, read};
    let at = |p: usize, n: usize| p.checked_add(n).ok_or("visible trigger address overflow");
    let word = |p| {
        read::<u64>(memory, p)
            .and_then(|n| usize::try_from(n).ok())
            .ok_or("visible trigger pointer unreadable")
    };
    let visible_vtable = engine_sites::at(base, VISIBLE_VTABLE_RVA)
        .ok_or("visible conjunction identity mismatch")?;
    if read::<u64>(memory, visible) != Some(visible_vtable as u64) {
        return Err("visible conjunction identity mismatch");
    }
    let children = Array::read(memory, at(visible, VISIBLE_CHILDREN)?, 8)
        .ok_or("visible children invalid")?;
    if children.count == 0 {
        return Ok((2, None));
    }
    match read::<u8>(memory, at(visible, VISIBLE_HAS_SOURCE)?) {
        Some(1) => {}
        Some(_) => return Ok((1, None)),
        None => return Err("visible source flag unreadable"),
    }
    let source = read::<[u8; 8]>(memory, at(visible, VISIBLE_SOURCE)?)
        .ok_or("visibility origin unreadable")?;
    let source = [
        u32::from_le_bytes(source[..4].try_into().unwrap()),
        u32::from_le_bytes(source[4..].try_into().unwrap()),
    ];
    let pool = word(
        engine_sites::at(base, SOURCE_FILES_RVA).ok_or("visible trigger address overflow")?,
    )?;
    let size = read::<i32>(memory, pool).ok_or("source filename pool size unreadable")?;
    if size < 0 || source[0] >= size as u32 {
        return Err("source filename index invalid");
    }
    let sentinel = word(at(pool, 8)?)?;
    let blocks =
        read::<u64>(memory, at(pool, 16)?).ok_or("source filename block count unreadable")?;
    let first = word(sentinel)?;
    let first_data = word(at(first, 16)?)?;
    let first_capacity = read::<i32>(memory, first_data)
        .filter(|n| *n > 0)
        .ok_or("source filename first capacity invalid")?;
    let mut node = word(at(sentinel, 8)?)?;
    let mut string = None;
    for _ in 0..blocks {
        if node == sentinel || node == 0 {
            break;
        }
        let data = word(at(node, 16)?)?;
        let header = read::<[u8; 8]>(memory, data).ok_or("source filename block unreadable")?;
        let header = [
            i32::from_le_bytes(header[..4].try_into().unwrap()),
            i32::from_le_bytes(header[4..].try_into().unwrap()),
        ];
        let start = header[0]
            .checked_sub(first_capacity)
            .filter(|n| *n >= 0)
            .ok_or("source filename block capacity invalid")?;
        if source[0] >= start as u32 {
            let index = source[0] - start as u32;
            if header[1] < 0 || header[1] > header[0] || index >= header[1] as u32 {
                return Err("source filename block index invalid");
            }
            string = Some(at(
                data,
                8usize
                    .checked_add(
                        (index as usize)
                            .checked_mul(32)
                            .ok_or("source filename offset overflow")?,
                    )
                    .ok_or("source filename offset overflow")?,
            )?);
            break;
        }
        node = word(at(node, 8)?)?;
    }
    let string = engine_native_memory::msvc_string::Descriptor::read(
        memory,
        string.ok_or("source filename block absent")?,
    )?;
    let end = used
        .checked_add(string.len)
        .ok_or("visibility filename overflow")?;
    if !names.ensure(end)? {
        return Err("visibility filename arena insufficient");
    }
    string.copy(memory, &mut names[*used..end])?;
    let origin = (*used, string.len, source[1]);
    *used = end;
    Ok((1, Some(origin)))
}
pub const ACTIVE: usize = 0x130;
pub const INJURY_DAYS: usize = 0x134;
pub const SIZE: usize = 0x138;
