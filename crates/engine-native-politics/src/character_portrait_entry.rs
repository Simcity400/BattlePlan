
pub const STRIDE: usize = 0x38;
pub const ROLE: usize = 0x00;
pub const SIZE: usize = 0x04;
pub const KIND: usize = 0x0c;
pub const IDENTITY: usize = 0x10;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Row<T = engine_native_memory::msvc_string::Text<256>> {
    pub category: u32,
    pub size: u32,
    pub is_set: u8,
    pub kind: u32,
    pub identity: T,
}
pub fn read(
    memory: &impl engine_native_memory::Memory,
    pointer: usize,
    output: &mut Row,
) -> Result<(), &'static str> {
    read_buffer(memory, pointer, output)
}

pub(crate) fn read_buffer<T: engine_native_memory::capture_text::Value>(
    memory: &impl engine_native_memory::Memory,
    pointer: usize,
    output: &mut Row<T>,
) -> Result<(), &'static str> {
    use engine_native::cnaval_combatant::field;
    use engine_native_memory::msvc_string;
    let mut header = [0; 16];
    output.identity = if pointer != 0
        && pointer
            .checked_add(IDENTITY + msvc_string::STRIDE)
            .is_some()
    {
        let address = pointer + IDENTITY;
        let mut length = [0; 8];
        let mut capacity = [0; 8];
        match memory.copy_scattered_prefetched(
            [
                pointer,
                address + msvc_string::LENGTH,
                address + msvc_string::CAPACITY,
            ],
            &mut [&mut header, &mut length, &mut capacity],
        ) {
            0 => return Err("naval field unreadable"),
            3 => T::from_layout(
                memory,
                address,
                u64::from_le_bytes(length),
                u64::from_le_bytes(capacity),
            ),
            _ => Err("portrait identity layout unreadable"),
        }
    } else {
        header = field::<[u8; 16]>(memory, pointer, 0)?;
        T::read(
            memory,
            pointer
                .checked_add(IDENTITY)
                .ok_or("portrait identity address overflow")?,
            true,
        )
    }
    .map_err(|_| {
        if T::GROWING {
            "portrait identity invalid"
        } else {
            "portrait identity invalid or exceeds256 bytes"
        }
    })?;
    head(header, output);
    Ok(())
}

fn head<T>(header: [u8; 16], output: &mut Row<T>) {
    output.category = u32::from_le_bytes(header[..4].try_into().unwrap());
    output.size = u32::from_le_bytes(header[4..8].try_into().unwrap());
    output.is_set = header[8];
    output.kind = u32::from_le_bytes(header[12..16].try_into().unwrap());
}

pub(crate) fn from_image<T: engine_native_memory::capture_text::Value>(
    holder: &crate::portrait_cache::HolderImage<'_>,
    index: usize,
) -> Result<Row<T>, &'static str> {
    let mut row = Row {
        identity: T::from_image(holder.identity(index)?)?,
        ..Row::default()
    };
    head(holder.entries()[index].head, &mut row);
    Ok(row)
}
