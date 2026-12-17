use crate::gpu::VertexLayout;
use std::collections::BTreeMap;

pub struct NativeBuffer<'a> {
    pub bytes: &'a [u8],
    pub size: u64,
    pub offset: u64,
    pub known: &'a [std::ops::Range<u64>],
}

pub struct PackedBuffers {
    pub layouts: Vec<VertexLayout>,
    pub bytes: Vec<Vec<u8>>,
}

pub fn pack_native(
    layouts: &[VertexLayout],
    buffers: &BTreeMap<u32, Option<NativeBuffer<'_>>>,
    vertices: u32,
    instances: u32,
) -> Result<PackedBuffers, String> {
    let mut out = PackedBuffers {
        layouts: Vec::new(),
        bytes: Vec::new(),
    };
    for (slot, layout) in layouts.iter().enumerate() {
        let mut packed = layout.clone();
        let mut stride = 0_u64;
        for attribute in &mut packed.attributes {
            attribute.offset = stride;
            stride = (stride + attribute.format.size() + 3) & !3;
        }
        packed.stride = stride;
        let count = match layout.step {
            wgpu::VertexStepMode::Vertex => vertices,
            wgpu::VertexStepMode::Instance => instances,
        };
        let size = stride
            .checked_mul(u64::from(count))
            .and_then(|size| usize::try_from(size).ok())
            .ok_or("packed native vertex allocation overflow")?;
        let mut bytes = Vec::new();
        bytes.try_reserve_exact(size).map_err(|e| e.to_string())?;
        bytes.resize(size, 0);
        if !layout.attributes.is_empty() {
            let buffer = buffers
                .get(&(slot as u32))
                .ok_or_else(|| format!("native vertex buffer slot {slot} has not been supplied"))?;
            if let Some(buffer) = buffer {
                let first = layout
                    .attributes
                    .iter()
                    .map(|a| a.offset)
                    .min()
                    .unwrap_or(0);
                let last = layout
                    .attributes
                    .iter()
                    .map(|a| a.offset + a.format.size())
                    .max()
                    .unwrap_or(0);
                let contiguous =
                    layout
                        .attributes
                        .iter()
                        .zip(&packed.attributes)
                        .all(|(input, output)| {
                            input.offset == first + output.offset
                                && input.format.size().is_multiple_of(4)
                        });
                for index in 0..u64::from(count) {
                    let base = index
                        .checked_mul(layout.stride)
                        .and_then(|value| value.checked_add(buffer.offset))
                        .ok_or("native vertex address overflow")?;
                    let span = base
                        .checked_add(last)
                        .filter(|end| *end <= buffer.size)
                        .is_some_and(|end| covered(buffer.known, base + first, end));
                    if span && contiguous {
                        let from = (base + first) as usize;
                        let target = (index * stride) as usize;
                        bytes[target..target + stride as usize]
                            .copy_from_slice(&buffer.bytes[from..from + stride as usize]);
                        continue;
                    }
                    for (input, output) in layout.attributes.iter().zip(&packed.attributes) {
                        let from = base
                            .checked_add(input.offset)
                            .ok_or("native vertex address overflow")?;
                        let end = from
                            .checked_add(input.format.size())
                            .ok_or("native vertex address overflow")?;
                        if end > buffer.size {
                            continue;
                        }
                        if !span && !covered(buffer.known, from, end) {
                            return Err(format!(
                                "native vertex buffer slot {slot}, record {index}, location {} reads unavailable bytes {from}..{end}",
                                input.shader_location
                            ));
                        }
                        let target = (index * stride + output.offset) as usize;
                        bytes[target..target + input.format.size() as usize]
                            .copy_from_slice(&buffer.bytes[from as usize..end as usize]);
                    }
                }
            }
        }
        out.layouts.push(packed);
        out.bytes.push(bytes);
    }
    Ok(out)
}

fn covered(known: &[std::ops::Range<u64>], from: u64, end: u64) -> bool {
    let mut index = known.partition_point(|range| range.end <= from);
    let mut at = from;
    while at < end {
        match known.get(index) {
            Some(range) if range.start <= at => at = range.end,
            _ => return false,
        }
        index += 1;
    }
    true
}
