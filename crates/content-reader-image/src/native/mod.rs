
mod engine_tga;
mod libjpeg;
mod libjpeg_idct;
mod load_dds;
mod standard;

use super::dds::{MipLevel, Texture, TextureFormat};
use std::cell::Cell;

const DEVICE_LIMIT: u32 = 16384;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Failure {
    Undecodable(String),
    Unsupported(String),
    Undefined(String),
    Device(String),
    OverBudget(String),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Decode {
    pub force_pow2_textures: bool,
}

thread_local! {
    static TEXEL_BUDGET: Cell<Option<(u64, bool)>> = const { Cell::new(None) };
}

pub fn decode_texture_image_within(
    name: &[u8],
    bytes: impl Into<crate::Bytes>,
    decode: Decode,
    max_texels: u64,
) -> Result<Texture, Failure> {
    struct Restore(Option<(u64, bool)>);
    impl Drop for Restore {
        fn drop(&mut self) {
            TEXEL_BUDGET.set(self.0);
        }
    }
    let _restore = Restore(TEXEL_BUDGET.replace(Some((max_texels, decode.force_pow2_textures))));
    decode_texture_image(name, bytes, decode)
}

pub fn decode_texture_image(name: &[u8], bytes: impl Into<crate::Bytes>, decode: Decode) -> Result<Texture, Failure> {
    let bytes = bytes.into();
    let mut steps = Vec::new();
    if bytes.len() > 3 && bytes.starts_with(b"DDS ") {
        match load_dds::load(&bytes)? {
            Some((texture, zero)) => return finish(texture, zero, decode),
            None => steps.push("DDS decoding refuses its DXT2/DXT4 code".to_owned()),
        }
    } else {
        steps.push("DDS probe finds no `DDS ` magic".to_owned());
    }
    if names_tga(name) {
        match engine_tga::load(&bytes)? {
            Ok((texture, zero)) => return finish(texture, zero, decode),
            Err(message) => steps.push(format!("Targa decoding: \"{message}\"")),
        }
    }
    match standard::load(&bytes, names_tga(name))? {
        Ok((texture, zero)) => finish(texture, zero, decode),
        Err(reason) => {
            steps.push(reason);
            Err(Failure::Undecodable(steps.join("; ")))
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Zero {
    Opaque,
    Transparent,
}

impl Zero {
    fn texel(self) -> [u8; 4] {
        match self {
            Self::Opaque => [0, 0, 0, 255],
            Self::Transparent => [0, 0, 0, 0],
        }
    }

    pub(super) fn of_32_bits(rgba: &[u8]) -> Self {
        if rgba.chunks_exact(4).all(|texel| texel[3] == 0xFF) {
            Self::Opaque
        } else {
            Self::Transparent
        }
    }
}

fn names_tga(name: &[u8]) -> bool {
    name.len() > 3 && name[name.len() - 4..].eq_ignore_ascii_case(b".tga")
}

fn finish(texture: Texture, zero: Zero, decode: Decode) -> Result<Texture, Failure> {
    let texture = if decode.force_pow2_textures {
        pad_power_of_two(texture, zero)?
    } else {
        texture
    };
    if texture.width == 0 || texture.height == 0 {
        return Err(zero_extent(texture.width, texture.height));
    }
    oversized(texture.width, texture.height)?;
    Ok(texture)
}

fn power_of_two(side: u32) -> u32 {
    let mut power = 1_u32;
    while power < side {
        power *= 2;
    }
    power
}

pub(super) fn pad_power_of_two(mut texture: Texture, zero: Zero) -> Result<Texture, Failure> {
    let (width, height) = (power_of_two(texture.width), power_of_two(texture.height));
    if (width, height) == (texture.width, texture.height) {
        return Ok(texture);
    }
    let (unit_side, unit) = texture.format.unit();
    let units = |texels: u32| (texels as usize).div_ceil(unit_side as usize);
    for face in &mut texture.mips {
        for (index, level) in face.iter_mut().enumerate() {
            let shift = |side: u32| side.checked_shr(index as u32).unwrap_or(0);
            let (padded_width, padded_height) = (shift(width), shift(height));
            if padded_width == 0 || padded_height == 0 {
                return Err(Failure::Undefined(format!(
                    "force_pow2_textures pads a {}x{} image to {width}x{height}, whose level \
                     {index} is {padded_width}x{padded_height}: power-of-two padding \
                     allocates it no texels, and texture creation uploads a texel from that \
                     empty buffer",
                    texture.width, texture.height
                )));
            }
            let (rows, row_bytes, pitch) = (
                units(level.height),
                units(level.width) * unit,
                units(padded_width) * unit,
            );
            let size = pitch * units(padded_height);
            let mut data = match texture.format {
                TextureFormat::Rgba8 => zero.texel().repeat(size / 4),
                _ => vec![0; size],
            };
            for row in 0..rows {
                data[row * pitch..row * pitch + row_bytes]
                    .copy_from_slice(&level.data[row * row_bytes..(row + 1) * row_bytes]);
            }
            *level = MipLevel {
                width: padded_width,
                height: padded_height,
                data: data.into(),
            };
        }
    }
    texture.width = width;
    texture.height = height;
    Ok(texture)
}

fn zero_extent(width: u32, height: u32) -> Failure {
    Failure::Undecodable(format!(
        "decodes to a {width}x{height} image, which texture creation refuses"
    ))
}

fn oversized(width: u32, height: u32) -> Result<(), Failure> {
    if width > DEVICE_LIMIT || height > DEVICE_LIMIT {
        return Err(Failure::Device(format!(
            "a {width}x{height} texture, past the {DEVICE_LIMIT} texels a feature-level-11 device \
             creates: whether texture creation succeeds depends on the device"
        )));
    }
    if let Some((max_texels, padded)) = TEXEL_BUDGET.get() {
        let [kept_width, kept_height] = if padded {
            [power_of_two(width), power_of_two(height)]
        } else {
            [width, height]
        };
        if u64::from(kept_width) * u64::from(kept_height) > max_texels {
            return Err(Failure::OverBudget(format!(
                "a {width}x{height} image ({kept_width}x{kept_height} as decoded) exceeds the \
                 {max_texels}-texel decode budget"
            )));
        }
    }
    Ok(())
}

fn rgba(width: u32, height: u32, pixels: Vec<u8>) -> Texture {
    Texture::from_rgba8(super::Rgba8Image {
        width,
        height,
        pixels,
    })
}

#[cfg(feature = "test-support")]
pub mod tests_support {

}
