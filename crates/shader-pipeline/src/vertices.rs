
use super::{ScalarKind, VertexInput};
mod native;
pub use native::{NativeBuffer, PackedBuffers, pack_native};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Declaration {
    Sprite,
    Text,
    Circular,
    LineChart,
}

impl Declaration {
    pub(super) const ALL: [Self; 4] = [Self::Sprite, Self::Text, Self::Circular, Self::LineChart];
}

pub struct Vertices<'a> {
    pub declaration: Declaration,
    pub bytes: &'a [u8],
    pub stride: usize,
    pub count: usize,
}

pub(super) struct Packing {
    inputs: Vec<Result<Input, String>>,
    components: usize,
}

struct Input {
    short: bool,
    kind: ScalarKind,
    semantic: String,
    offset: usize,
    components: usize,
    output: usize,
    bgra: bool,
}

impl Packing {
    pub(super) fn new(declaration: Declaration, inputs: &[VertexInput]) -> Self {
        Self {
            components: inputs.iter().map(|input| input.components as usize).sum(),
            inputs: inputs.iter().map(|input| {
                if input.kind != ScalarKind::Float && declaration != Declaration::LineChart {
                    return Err(format!(
                        "native {declaration:?} declaration supplies floats for {:?}, shader expects {:?}",
                        input.semantic, input.kind
                    ));
                }
                let semantic = input.semantic.to_ascii_uppercase();
                let (offset, components, bgra) = match (declaration, semantic.as_str()) {
                    (Declaration::Sprite | Declaration::Text, "POSITION" | "POSITION0") => (0, 3, false),
                    (Declaration::Sprite | Declaration::Text, "TEXCOORD" | "TEXCOORD0") => (12, 2, false),
                    (Declaration::Text, "COLOR" | "COLOR0") => (20, 4, true),
                    (Declaration::Text, "COLOR1") => (24, 4, true),
                    (Declaration::Circular, "POSITION" | "POSITION0") => (0, 2, false),
                    (Declaration::Circular, "TEXCOORD" | "TEXCOORD0") => (8, 2, false),
                    (Declaration::Circular, "TEXCOORD1") => (16, 2, false),
                    (Declaration::LineChart, "POSITION" | "POSITION0") => (0, 4, false),
                    _ => return Err(format!("native {declaration:?} declaration has no {:?} input", input.semantic)),
                };
                Ok(Input {
                    short: declaration == Declaration::LineChart,
                    kind: input.kind,
                    semantic: input.semantic.clone(), offset, components,
                    output: input.components as usize, bgra,
                })
            }).collect(),
        }
    }

    pub(super) fn pack_into(
        &self,
        vertices: &Vertices<'_>,
        packed: &mut Vec<f32>,
    ) -> Result<(), String> {
        packed.clear();
        let reserve = vertices
            .count
            .min(vertices.bytes.len() / vertices.stride.max(1));
        packed.reserve(
            reserve
                .checked_mul(self.components)
                .ok_or("vertex size overflow")?,
        );
        for vertex in 0..vertices.count {
            let base = vertex
                .checked_mul(vertices.stride)
                .ok_or("vertex offset overflow")?;
            for input in &self.inputs {
                let input = input.as_ref().map_err(Clone::clone)?;
                let from = base
                    .checked_add(input.offset)
                    .ok_or("vertex offset overflow")?;
                let size = if input.bgra {
                    4
                } else if input.short {
                    input.components * 2
                } else {
                    input.components * 4
                };
                let end = from.checked_add(size).ok_or("vertex offset overflow")?;
                let bytes = vertices.bytes.get(from..end).ok_or_else(|| format!("native {:?} input {:?} at vertex {vertex} reads beyond supplied buffer ({} bytes)", vertices.declaration, input.semantic, vertices.bytes.len()))?;
                let mut value = [0.0, 0.0, 0.0, 1.0];
                if input.short {
                    for (dst, bytes) in bytes.chunks_exact(2).enumerate() {
                        let value_raw = i16::from_le_bytes(bytes.try_into().unwrap()) as i32;
                        value[dst] = match input.kind {
                            ScalarKind::Float => value_raw as f32,
                            ScalarKind::Sint | ScalarKind::Uint => f32::from_bits(value_raw as u32),
                        };
                    }
                } else if input.bgra {
                    for (dst, src) in [2, 1, 0, 3].into_iter().enumerate() {
                        value[dst] = f32::from(bytes[src]) / 255.0;
                    }
                } else {
                    for (dst, bytes) in bytes.chunks_exact(4).enumerate() {
                        value[dst] = f32::from_le_bytes(bytes.try_into().unwrap());
                    }
                }
                packed.extend_from_slice(&value[..input.output]);
            }
        }
        Ok(())
    }
}

impl Vertices<'_> {
    pub(super) fn pack(&self, inputs: &[VertexInput]) -> Result<Vec<f32>, String> {
        let mut packed = Vec::new();
        Packing::new(self.declaration, inputs).pack_into(self, &mut packed)?;
        Ok(packed)
    }
}
