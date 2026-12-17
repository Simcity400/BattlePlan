use content_reader_image::{Rgba8Image, dds, rgba::bc_block};
use std::io;
use viewer_runtime::errors::invalid;

pub(super) fn rgba8(texture: &dds::Texture) -> io::Result<dds::Texture> {
    let block_size = match texture.format {
        dds::TextureFormat::Bc1 => 8,
        dds::TextureFormat::Bc2 | dds::TextureFormat::Bc3 => 16,
        dds::TextureFormat::Rgba8 => return Ok(texture.clone()),
        dds::TextureFormat::Bc7 { .. } => {
            return Err(invalid("BC7 has no counter-icon CPU expansion"));
        }
        dds::TextureFormat::B5G6R5 | dds::TextureFormat::B5G5R5A1 => {
            return Err(invalid("16-bit format has no counter-icon CPU expansion"));
        }
    };
    if texture.faces != 1 {
        return Err(invalid("a cube texture cannot be decoded to one image"));
    }
    let length = (texture.width as usize)
        .checked_mul(texture.height as usize)
        .and_then(|n| n.checked_mul(4))
        .ok_or_else(|| invalid("texture size overflows"))?;
    let mut pixels = Vec::new();
    pixels
        .try_reserve_exact(length)
        .map_err(|_| invalid("texture exceeds available memory"))?;
    pixels.resize(length, 0);
    let columns = texture.width.div_ceil(4);
    for (index, block) in texture.base().data.chunks_exact(block_size).enumerate() {
        for (i, pixel) in bc_block(block, texture.format).into_iter().enumerate() {
            let x = (index as u32 % columns) * 4 + i as u32 % 4;
            let y = (index as u32 / columns) * 4 + i as u32 / 4;
            if x < texture.width && y < texture.height {
                let offset = ((y * texture.width + x) * 4) as usize;
                pixels[offset..offset + 4].copy_from_slice(&pixel);
            }
        }
    }
    Ok(dds::Texture::from_rgba8(Rgba8Image {
        width: texture.width,
        height: texture.height,
        pixels,
    }))
}
