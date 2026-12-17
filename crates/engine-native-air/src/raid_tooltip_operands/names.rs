use super::*;
use engine_native::cname_group_member as member;
use engine_native_memory::msvc_string;
use engine_sites::{Rva, after_strength};

pub struct StoredString {
    pub len: usize,
    source: usize,
    inline: Option<[u8; 16]>,
    whole: bool,
}

impl StoredString {
    pub fn read(memory: &impl Memory, at: usize) -> Result<Self, NameReadError> {
        Self::parse(memory, at, None)
    }

    pub(crate) fn read_whole(memory: &impl Memory, at: usize) -> Result<Self, NameReadError> {
        let header = engine_native_memory::read::<[u8; msvc_string::STRIDE]>(memory, at);
        Ok(Self {
            whole: true,
            ..Self::parse(memory, at, header)?
        })
    }

    pub(crate) fn from_whole_header(
        memory: &impl Memory,
        at: usize,
        header: [u8; msvc_string::STRIDE],
    ) -> Result<Self, NameReadError> {
        Ok(Self {
            whole: true,
            ..Self::parse(memory, at, Some(header))?
        })
    }

    fn parse(
        memory: &impl Memory,
        at: usize,
        header: Option<[u8; msvc_string::STRIDE]>,
    ) -> Result<Self, NameReadError> {
        use NameReadError::{Header, NullPointer, Overflow, Unreadable};
        let word = |offset: usize| match header {
            Some(header) => Ok(u64::from_le_bytes(
                header[offset..offset + 8].try_into().unwrap(),
            )),
            None => field::<u64>(memory, at, offset).map_err(|_| Unreadable),
        };
        let len = word(msvc_string::LENGTH)?;
        let capacity = word(msvc_string::CAPACITY)?;
        if len > capacity || capacity < msvc_string::INLINE_CAPACITY {
            return Err(Header);
        }
        let (source, inline) = if capacity == msvc_string::INLINE_CAPACITY {
            (at, header.map(|header| header[..16].try_into().unwrap()))
        } else {
            (usize::try_from(word(0)?).map_err(|_| Overflow)?, None)
        };
        if source == 0 {
            return Err(NullPointer);
        }
        let len = usize::try_from(len).map_err(|_| Overflow)?;
        let copied = len.checked_add(1).ok_or(Overflow)?;
        source.checked_add(copied).ok_or(Overflow)?;
        Ok(Self {
            len,
            source,
            inline,
            whole: false,
        })
    }

    pub(crate) fn source(&self) -> usize {
        self.source
    }

    pub(crate) fn inline_bytes(&self) -> Option<&[u8; 16]> {
        self.inline.as_ref()
    }

    pub fn copy(&self, memory: &impl Memory, output: &mut [u8]) -> Result<(), NameReadError> {
        use NameReadError::{Overflow, Terminator, Unreadable};
        let output = output.get_mut(..self.len).ok_or(Overflow)?;
        if let Some(inline) = &self.inline {
            if inline[self.len] != 0 {
                return Err(Terminator);
            }
            output.copy_from_slice(&inline[..self.len]);
            return Ok(());
        }
        if self.whole {
            let mut terminator = [0_u8; 1];
            let copied = memory.copy_scattered(
                [self.source, self.source + self.len],
                &mut [&mut *output, &mut terminator],
            );
            return match copied {
                2 if terminator[0] == 0 => Ok(()),
                2 => Err(Terminator),
                0 => match field::<u8>(memory, self.source, self.len) {
                    Ok(0) | Err(_) => Err(Unreadable),
                    Ok(_) => Err(Terminator),
                },
                _ => Err(Unreadable),
            };
        }
        if field::<u8>(memory, self.source, self.len).map_err(|_| Unreadable)? != 0 {
            return Err(Terminator);
        }
        if !engine_native_memory::read_slice(memory, self.source, output) {
            return Err(Unreadable);
        }
        Ok(())
    }
}

fn string(
    memory: &impl Memory,
    at: usize,
    kind: u32,
    sink: &mut Sink<'_>,
) -> Result<(), NameReadError> {
    use NameReadError::{Overflow, Terminator, Unreadable};
    let StoredString { len, source, .. } = StoredString::read(memory, at)?;
    let raw_len = i64::try_from(len).map_err(|_| Overflow)?;
    let copied = len.checked_add(1).ok_or(Overflow)?;
    let count = len.div_ceil(8).checked_add(1).ok_or(Overflow)?;
    let end = sink.required.checked_add(count).ok_or(Overflow)?;
    let ordinal = sink
        .ordinal
        .checked_add(u32::try_from(count).map_err(|_| Overflow)?)
        .ok_or(Overflow)?;
    if end <= sink.rows.len() {
        // SAFETY: count rows hold at least len+1 bytes; only a successful
        // copy's initialized prefix is read, and every Row field accepts all bits.
        unsafe {
            let rows = sink.rows.as_mut_ptr().add(sink.required);
            {
                let scratch = std::slice::from_raw_parts_mut(
                    rows.cast::<std::mem::MaybeUninit<u8>>(),
                    copied,
                );
                let bytes =
                    engine_native_memory::memory::read_slice_uninit(memory, source, scratch).ok_or(Unreadable)?;
                if bytes[len] != 0 {
                    return Err(Terminator);
                }
            }
            for index in (0..count - 1).rev() {
                let mut bytes = [0; 8];
                std::ptr::copy_nonoverlapping(
                    rows.cast::<u8>().add(index * 8),
                    bytes.as_mut_ptr(),
                    (len - index * 8).min(8),
                );
                rows.add(index + 1).write(Row {
                    raid: sink.raid,
                    ordinal: sink.ordinal + index as u32 + 1,
                    kind,
                    key: index as u32,
                    raw: i64::from_le_bytes(bytes),
                });
            }
            rows.write(Row {
                raid: sink.raid,
                ordinal: sink.ordinal,
                kind,
                key: u32::MAX,
                raw: raw_len,
            });
        }
        sink.required = end;
        sink.ordinal = ordinal;
        return Ok(());
    }
    if field::<u8>(memory, source, len).map_err(|_| Unreadable)? != 0 {
        return Err(Terminator);
    }
    sink.push(kind, u32::MAX, raw_len).map_err(|_| Overflow)?;
    for offset in (0..len).step_by(8) {
        let mut bytes = [0; 8];
        if !engine_native_memory::read_slice(memory, source + offset, &mut bytes[..(len - offset).min(8)]) {
            return Err(Unreadable);
        }
        sink.push(kind, (offset / 8) as u32, i64::from_le_bytes(bytes))
            .map_err(|_| Overflow)?;
    }
    Ok(())
}

pub(super) fn capture(
    m: &impl Memory,
    base: usize,
    army: Option<usize>,
    wing: Option<usize>,
    sink: &mut Sink<'_>,
) -> Result<(), &'static str> {
    sink.push(NAME, ARMY_RESOLVED, i64::from(army.is_some()))?;
    sink.push(NAME, WING_RESOLVED, i64::from(wing.is_some()))?;
    let reference = if let Some(p) = army {
        field(m, p, 0x32c)?
    } else if let Some(p) = wing {
        field(m, p, after_strength(crate::cair_wing::transport_operands::RAID_REFERENCE))?
    } else {
        return Ok(());
    };
    sink.push(NAME, UNIT_RAID_REFERENCE, reference as i64)?;
    sink.push(
        NAME,
        UNIT_RAID_RESOLVED,
        i64::from(creference_registry::resolve(m, base, reference)?.is_some()),
    )?;
    let Some(army) = army else {
        return independent_string(m, wing.unwrap() + after_strength(crate::cair_wing::NAME), WING_NAME, sink);
    };
    let p = field::<u64>(m, army, 0x340)? as usize;
    member(m, base, p, NAME, NAME_GROUP, CUSTOM_NAME, None, sink)
}

fn independent_string(
    m: &impl Memory,
    at: usize,
    kind: u32,
    sink: &mut Sink<'_>,
) -> Result<(), &'static str> {
    let first = (sink.required, sink.ordinal);
    if let Err(error) = string(m, at, kind, sink) {
        (sink.required, sink.ordinal) = first;
        sink.push(kind, u32::MAX, error.code())?;
    }
    Ok(())
}

#[expect(
    clippy::too_many_arguments,
    reason = "the caller selects the scalar, group, custom and cached output kinds that label the rows, and the sink is caller-owned"
)]
fn member(
    m: &impl Memory,
    base: usize,
    p: usize,
    scalar: u32,
    group_kind: u32,
    custom_kind: u32,
    cached_kind: Option<u32>,
    sink: &mut Sink<'_>,
) -> Result<(), &'static str> {
    context::authenticate(m, base, p, member::VTABLE_RVA)?;
    if let Some(kind) = cached_kind {
        independent_string(m, p + member::CACHED_NAME, kind, sink)?;
    }
    let ty = field::<i32>(m, p, member::TYPE)?;
    sink.push(scalar, member::TYPE as u32, i64::from(ty))?;
    sink.push(
        scalar,
        member::ORDER as u32,
        i64::from(field::<i32>(m, p, member::ORDER)?),
    )?;
    let (_, len, ordered, programmatic) = member::custom(m, base, p)?;
    sink.push(scalar, member::FLAG_A as u32, i64::from(ordered))?;
    sink.push(scalar, member::FLAG_B as u32, i64::from(programmatic))?;
    sink.push(scalar, member::OVERRIDE_NAME_LENGTH as u32, len as i64)?;
    if len != 0 {
        return if programmatic == 0 {
            string(m, p + member::OVERRIDE_NAME, custom_kind, sink).map_err(NameReadError::reason)
        } else {
            Ok(())
        };
    }
    let group = match ty {
        0 => {
            let reference = field::<u64>(m, p, 0x58)?;
            sink.push(scalar, 0x58, reference as i64)?;
            let Some(template) = creference_registry::resolve(m, base, reference)? else {
                return Ok(());
            };
            context::authenticate(
                m,
                base,
                template,
                engine_native::creferenced_division_template::VTABLE_RVA,
            )?;
            field::<u64>(m, template, 0x1d0)? as usize
        }
        1 => {
            let mut variant = field::<u64>(m, p, 0x50)? as usize;
            if variant == 0 {
                let ship = field::<u64>(m, p, 0x40)? as usize;
                if ship == 0 {
                    return Ok(());
                }
                context::authenticate(m, base, ship, engine_native::cship::VTABLE_RVA)?;
                let entries = engine_native::cequipment_variant::pool::entries(m, base, ship + 0x40)?;
                let mut best = None;
                for i in 0..entries.count {
                    let at = entries
                        .element(i, 16)
                        .ok_or("raid source ship equipment index invalid")?;
                    let amount = field::<i64>(m, at, 8)?;
                    if best.is_none_or(|(_, old)| amount > old) {
                        best = Some((field::<u64>(m, at, 0)? as usize, amount));
                    }
                }
                variant = best.map_or(0, |(p, _)| p);
            }
            if variant == 0 {
                return Ok(());
            }
            context::authenticate(m, base, variant, engine_native_parts::equipment_variant_identity::VTABLE_RVA)?;
            let names = after_strength(engine_native::cequipment_variant::DIVISION_NAMES_GROUP);
            field::<u64>(m, variant, names)? as usize
        }
        _ => return Ok(()),
    };
    if group != 0 {
        context::authenticate(m, base, group, Rva(0x029b_3cd8))?;
        string(m, group + 8, group_kind, sink).map_err(NameReadError::reason)?;
    }
    Ok(())
}

pub(super) fn source(
    m: &impl Memory,
    base: usize,
    raid: usize,
    sink: &mut Sink<'_>,
) -> Result<(), &'static str> {
    let source = raid + craid_instance::SOURCE;
    if field::<u8>(m, source, 4)? == 0 || !matches!(field::<u32>(m, source, 0)?, 3 | 4) {
        return Ok(());
    }
    let reference = field::<u64>(m, source, 0x10)?;
    sink.push(REFERENCES, 2, reference as i64)?;
    let ship = creference_registry::resolve(m, base, reference)?;
    sink.push(NAME, SOURCE_SHIP_RESOLVED, i64::from(ship.is_some()))?;
    if let Some(ship) = ship {
        context::authenticate(m, base, ship, engine_native::cship::VTABLE_RVA)?;
        member(
            m,
            base,
            field::<u64>(m, ship, after_strength(engine_native::cship::NAME_MEMBER))? as usize,
            SOURCE_NAME,
            SOURCE_NAME_GROUP,
            SOURCE_CUSTOM_NAME,
            Some(SOURCE_CACHED_NAME),
            sink,
        )?;
    }
    Ok(())
}
