use engine_native::{ccharacter, cunit_leader};
use engine_native_memory::{Memory, read, walk::Buffer};
use engine_sites::Rva;

pub const ROLE_VTABLE_RVA: Rva = Rva(0x02a3_a8a8);
pub const ROLE_VISIBLE: usize = 0x48;
pub const CHARACTER_TEMPLATE_ROLE: usize = 0x230;

#[expect(
    clippy::type_complexity,
    reason = "Retain visibility status and the independently optional filename span and source line."
)]
pub fn visibility(
    memory: &impl Memory,
    base: usize,
    leader: usize,
    character: usize,
    names: &mut Buffer<'_, u8>,
    used: &mut usize,
) -> Result<(u8, Option<(usize, usize, u32)>), &'static str> {
    let at = |p: usize, n: usize| p.checked_add(n).ok_or("unit leader visibility address overflow");
    let word = |p| {
        read::<u64>(memory, p)
            .and_then(|n| usize::try_from(n).ok())
            .ok_or("unit leader visibility pointer unreadable")
    };
    let mut role = word(at(leader, cunit_leader::VISIBILITY_CHOICE)?)?;
    if role == 0 {
        let linked = read::<u8>(memory, at(leader, cunit_leader::TEMPLATE_VISIBILITY)?)
            .ok_or("unit leader template link unreadable")?;
        if linked != 0 {
            let template = word(at(character, ccharacter::TEMPLATE)?)?;
            if template != 0 {
                let vtable = engine_sites::at(base, ccharacter::template::VTABLE_RVA)
                    .ok_or("character template identity mismatch")?;
                if read::<u64>(memory, template) != Some(vtable as u64) {
                    return Err("character template identity mismatch");
                }
                role = word(at(template, CHARACTER_TEMPLATE_ROLE)?)?;
            }
        }
    }
    if role == 0 {
        return Ok((0, None));
    }
    let vtable = engine_sites::at(base, ROLE_VTABLE_RVA).ok_or("unit leader role identity mismatch")?;
    if read::<u64>(memory, role) != Some(vtable as u64) {
        return Err("unit leader role identity mismatch");
    }
    crate::cscientist::visible_origin(memory, base, at(role, ROLE_VISIBLE)?, names, used)
}
