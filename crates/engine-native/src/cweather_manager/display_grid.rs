
use super::*;

pub fn display_grid_size(memory: &impl Memory, base: usize) -> Result<[u32; 2], &'static str> {
    let map = engine_sites::at(base, engine_native_parts::cmap::SINGLETON_RVA)
        .and_then(|address| read::<u64>(memory, address))
        .and_then(|pointer| usize::try_from(pointer).ok())
        .filter(|&pointer| pointer != 0)
        .ok_or("weather display map absent or unreadable")?;
    let address = map
        .checked_add(engine_native_parts::cmap::WIDTH)
        .ok_or("weather display dimensions overflow")?;
    let mut bytes = [0; 8];
    if !engine_native_memory::read_slice(memory, address, &mut bytes) {
        return Err("weather display dimensions unreadable");
    }
    let dimensions = [
        i32::from_le_bytes(bytes[..4].try_into().unwrap()),
        i32::from_le_bytes(bytes[4..].try_into().unwrap()),
    ];
    if dimensions.iter().any(|&size| size / 4 <= 0) {
        return Err("weather display grid has no cells");
    }
    Ok(dimensions.map(|size| (size / 4) as u32))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DisplayGrid {
    pub size: [u32; 2],
    pub refresh_interval: i64,
    pub refresh_identity: u64,
    manager: usize,
    planes: [usize; 2],
}

impl DisplayGrid {
    pub fn edge_bytes(&self) -> Result<usize, &'static str> {
        (self.size[0] as usize)
            .checked_add(self.size[1] as usize)
            .and_then(|cells| cells.checked_sub(1))
            .and_then(|cells| cells.checked_mul(2))
            .ok_or("weather display edge length overflow")
    }

    pub fn read_edges(&self, memory: &impl Memory, output: &mut [u8]) -> Result<(), &'static str> {
        let required = self.edge_bytes()?;
        let output = output
            .get_mut(..required)
            .ok_or("weather display edge capacity exhausted")?;
        let [width, height] = self.size.map(|size| size as usize);
        let cells = required / 2;
        const FIELD: [RecordField; 1] = [RecordField {
            source_offset: 0,
            destination_offset: 0,
            len: 1,
        }];
        const LAYOUT: RecordLayout<'static> =
            RecordLayout::new(&FIELD, 1).expect("valid edge layout");
        for (plane, bytes) in self.planes.into_iter().zip(output.chunks_exact_mut(cells)) {
            let column = plane
                .checked_add(width - 1)
                .ok_or("weather display edge address overflow")?;
            if memory.copy_records(
                RecordSources::Strided {
                    base: column,
                    stride: width,
                    count: height - 1,
                },
                &LAYOUT,
                &mut bytes[..height - 1],
            ) != height - 1
            {
                return Err("weather display edge column unreadable");
            }
            let row = width
                .checked_mul(height - 1)
                .and_then(|offset| plane.checked_add(offset))
                .ok_or("weather display edge address overflow")?;
            if !engine_native_memory::read_slice(memory, row, &mut bytes[height - 1..]) {
                return Err("weather display edge row unreadable");
            }
        }
        require_boundary_unqueued(memory, self.manager, self.size)?;
        if read_display_identity(memory, self.manager)? != self.refresh_identity {
            return Err("weather display refreshed during boundary copy");
        }
        Ok(())
    }
}

impl<M: Memory> Reader<'_, M> {
    pub fn display_grid(&self) -> Result<DisplayGrid, &'static str> {
        read_display_grid(self.memory, self.base, self.pointer)
    }
}

fn read_display_identity(memory: &impl Memory, manager: usize) -> Result<u64, &'static str> {
    movement_field(memory, manager, DISPLAY_REFRESH_IDENTITY)
        .map_err(|_| "weather display refresh identity unreadable")
}

fn require_boundary_unqueued(
    memory: &impl Memory,
    manager: usize,
    size: [u32; 2],
) -> Result<(), &'static str> {
    let queued: i32 = movement_field(memory, manager, DISPLAY_WORK_COUNT)
        .map_err(|_| "weather display work count unreadable")?;
    let corner = size[0] as usize - 1;
    let queued = usize::try_from(queued).map_err(|_| "weather display work count invalid")?;
    if queued <= corner {
        return Ok(());
    }
    let storage = || movement_field::<[u8; 12]>(memory, manager, DISPLAY_WORK_QUEUE).map_err(|_| "weather display work queue unreadable");
    let held = storage()?;
    let pointer = u64::from_le_bytes(held[..8].try_into().unwrap());
    let capacity = i32::from_le_bytes(held[DISPLAY_WORK_CAPACITY - DISPLAY_WORK_QUEUE..][..4].try_into().unwrap());
    if usize::try_from(capacity).map_or(true, |capacity| queued > capacity) || pointer == 0 {
        return Err("weather display work queue inconsistent");
    }
    let entry: i32 = usize::try_from(pointer)
        .ok()
        .and_then(|queue| queue.checked_add(corner.checked_mul(4)?))
        .and_then(|address| read(memory, address))
        .ok_or("weather display work queue unreadable")?;
    if storage()? != held {
        return Err("weather display work queue moved during its read");
    }
    if usize::try_from(entry) == Ok(corner) {
        return Err("weather display whole-grid rebuild queued");
    }
    Ok(())
}

pub fn read_display_grid(
    memory: &impl Memory,
    base: usize,
    manager: usize,
) -> Result<DisplayGrid, &'static str> {
    let size = display_grid_size(memory, base)?;
    let extent = (size[0] as usize)
        .checked_mul(size[1] as usize)
        .ok_or("weather display grid extent overflow")?;
    let refresh_identity = read_display_identity(memory, manager)?;
    require_boundary_unqueued(memory, manager, size)?;
    let fields = FieldBatch::gather(
        memory,
        movement_fields(
            manager,
            [(DISPLAY_REFRESH_INTERVAL, 8), (DISPLAY_GRID_SNOW, 16)],
        ),
    );
    let refresh_interval = fields
        .get::<i64>(memory, 0)
        .ok_or("weather display refresh interval unreadable")?;
    let bytes = fields
        .get::<[u8; 16]>(memory, 1)
        .ok_or("weather display grid pointers unreadable")?;
    let pointers = [
        u64::from_le_bytes(bytes[..8].try_into().unwrap()),
        u64::from_le_bytes(bytes[8..].try_into().unwrap()),
    ];
    let mut planes = [0; 2];
    for (plane, pointer) in planes.iter_mut().zip(pointers) {
        *plane = usize::try_from(pointer)
            .ok()
            .filter(|&p| p != 0 && p.checked_add(extent).is_some())
            .ok_or("weather display grid absent or invalid")?;
    }
    Ok(DisplayGrid {
        size,
        refresh_interval,
        refresh_identity,
        manager,
        planes,
    })
}
