
use super::{Failure, Zero, oversized, rgba};
use crate::dds::Texture;

const SHORT: &str = "Targa header is shorter than 18 bytes.";
const COLOUR_MAP: &str = "Targa colour maps are unsupported.";
const NOT_TRUE_COLOUR: &str = "Targa image type must be raw or run-length true colour.";
const DEPTH: &str = "Targa pixel depth must be 16, 24 or 32 bits.";

fn beyond(what: &str) -> Failure {
    Failure::Undefined(format!(
        "a Targa whose {what}: the Targa decoding step reads or writes past its buffers"
    ))
}

pub(super) fn load(bytes: &[u8]) -> Result<Result<(Texture, Zero), &'static str>, Failure> {
    if bytes.len() < 18 {
        return Ok(Err(SHORT));
    }
    if bytes[1] != 0 {
        return Ok(Err(COLOUR_MAP));
    }
    let image_type = bytes[2];
    if image_type.wrapping_sub(2) & 0xF7 != 0 {
        return Ok(Err(NOT_TRUE_COLOUR));
    }
    let (stored, kept) = match bytes[16] {
        32 => (4, 4),
        24 => (3, 3),
        16 => (2, 3),
        _ => return Ok(Err(DEPTH)),
    };
    let width = u32::from(u16::from_le_bytes([bytes[12], bytes[13]]));
    let height = u32::from(u16::from_le_bytes([bytes[14], bytes[15]]));
    oversized(width, height)?;
    let total = width as usize * height as usize * kept;
    let mut data = bytes.get(18 + usize::from(bytes[0])..).unwrap_or_default();
    let mut out = Vec::with_capacity(total);
    let take = |data: &mut &[u8]| -> Result<[u8; 4], Failure> {
        let Some(pixel) = data.get(..stored) else {
            return Err(beyond("pixels run past the file"));
        };
        *data = &data[stored..];
        Ok(match stored {
            2 => {
                let value = u16::from_le_bytes([pixel[0], pixel[1]]);
                [
                    ((value & 0x1F) << 3) as u8,
                    (((value >> 5) & 0x1F) << 3) as u8,
                    (((value >> 10) & 0x1F) << 3) as u8,
                    0,
                ]
            }
            3 => [pixel[0], pixel[1], pixel[2], 0],
            _ => [pixel[0], pixel[1], pixel[2], pixel[3]],
        })
    };
    if image_type == 2 {
        while out.len() < total {
            out.extend_from_slice(&take(&mut data)?[..kept]);
        }
    } else {
        while out.len() < total {
            let Some((&packet, rest)) = data.split_first() else {
                return Err(beyond("run-length packets run past the file"));
            };
            data = rest;
            let count = usize::from(packet & 0x7F) + 1;
            if out.len() + count * kept > total {
                return Err(beyond("run-length packet runs past the image"));
            }
            if packet & 0x80 != 0 {
                let pixel = take(&mut data)?;
                for _ in 0..count {
                    out.extend_from_slice(&pixel[..kept]);
                }
            } else {
                for _ in 0..count {
                    out.extend_from_slice(&take(&mut data)?[..kept]);
                }
            }
        }
    }
    let (width_usize, height_usize) = (width as usize, height as usize);
    let descriptor = bytes[17] & 0x30;
    let mut pixels = Vec::with_capacity(width_usize * height_usize * 4);
    for row in 0..height_usize {
        let stored_row = if descriptor & 0x20 != 0 {
            row
        } else {
            height_usize - 1 - row
        };
        for column in 0..width_usize {
            let stored_column = if descriptor & 0x10 != 0 {
                width_usize - 1 - column
            } else {
                column
            };
            let at = (stored_row * width_usize + stored_column) * kept;
            let texel = &out[at..at + kept];
            pixels.extend_from_slice(&[
                texel[2],
                texel[1],
                texel[0],
                if kept == 4 { texel[3] } else { 255 },
            ]);
        }
    }
    let zero = if kept == 4 {
        Zero::Transparent
    } else {
        Zero::Opaque
    };
    Ok(Ok((rgba(width, height, pixels), zero)))
}
