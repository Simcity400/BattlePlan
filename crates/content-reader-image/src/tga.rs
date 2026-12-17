
use std::io;

use super::{Rgba8Image, invalid, reserved};

const HEADER: usize = 18;
const RIGHT_TO_LEFT: u8 = 0x10;
const TOP_TO_BOTTOM: u8 = 0x20;

fn pixel(bytes: &[u8], depth: u8) -> [u8; 4] {
    match depth {
        8 => [bytes[0], bytes[0], bytes[0], 255],
        16 => {
            let value = u16::from_le_bytes([bytes[0], bytes[1]]);
            let expand = |channel: u16| ((channel * 255 + 15) / 31) as u8;
            [
                expand((value >> 10) & 0x1f),
                expand((value >> 5) & 0x1f),
                expand(value & 0x1f),
                255,
            ]
        }
        24 => [bytes[2], bytes[1], bytes[0], 255],
        _ => [bytes[2], bytes[1], bytes[0], bytes[3]],
    }
}

fn unpack(input: &[u8], unit: usize, count: usize) -> io::Result<Vec<u8>> {
    let total = count
        .checked_mul(unit)
        .ok_or_else(|| invalid("Targa pixel count overflows"))?;
    let mut out = reserved(total, "Targa image")?;
    let mut offset = 0;
    while out.len() < total {
        let packet = *input
            .get(offset)
            .ok_or_else(|| invalid("truncated Targa run-length packet"))?;
        offset += 1;
        let run = usize::from(packet & 0x7f) + 1;
        let taken = if packet & 0x80 == 0 { run } else { 1 };
        let end = offset
            .checked_add(taken * unit)
            .ok_or_else(|| invalid("Targa packet offset overflows"))?;
        let source = input
            .get(offset..end)
            .ok_or_else(|| invalid("truncated Targa run-length data"))?;
        if out.len() + run * unit > total {
            return Err(invalid("Targa run-length data overruns the image"));
        }
        if packet & 0x80 == 0 {
            out.extend_from_slice(source);
        } else {
            for _ in 0..run {
                out.extend_from_slice(source);
            }
        }
        offset = end;
    }
    Ok(out)
}

pub fn decode(input: &[u8]) -> io::Result<Rgba8Image> {
    let head = input
        .get(..HEADER)
        .ok_or_else(|| invalid("truncated Targa header"))?;
    let id_length = usize::from(head[0]);
    let color_map = head[1];
    let image_type = head[2];
    let width = u32::from(u16::from_le_bytes([head[12], head[13]]));
    let height = u32::from(u16::from_le_bytes([head[14], head[15]]));
    let depth = head[16];
    let descriptor = head[17];
    if color_map != 0 {
        return Err(invalid("colour-mapped Targa images are not supported"));
    }
    let greyscale = match image_type {
        2 | 10 => false,
        3 | 11 => true,
        other => {
            return Err(invalid(format!(
                "unsupported Targa image type {other}; only 2, 3, 10 and 11 are read"
            )));
        }
    };
    if !matches!(depth, 8 | 16 | 24 | 32) {
        return Err(invalid(format!("unsupported Targa pixel depth {depth}")));
    }
    if greyscale && depth != 8 {
        return Err(invalid(format!(
            "greyscale Targa images must be 8-bit, not {depth}-bit"
        )));
    }
    if !greyscale && depth == 8 {
        return Err(invalid("true-colour Targa images must be at least 16-bit"));
    }
    if width == 0 || height == 0 {
        return Err(invalid("Targa dimensions must be nonzero"));
    }
    let unit = usize::from(depth) / 8;
    let count = (width as usize)
        .checked_mul(height as usize)
        .ok_or_else(|| invalid("Targa pixel count overflows"))?;
    let start = HEADER
        .checked_add(id_length)
        .ok_or_else(|| invalid("Targa identification field overflows"))?;
    let body = input
        .get(start..)
        .ok_or_else(|| invalid("truncated Targa identification field"))?;
    let stored = if image_type >= 9 {
        unpack(body, unit, count)?
    } else {
        let end = count
            .checked_mul(unit)
            .ok_or_else(|| invalid("Targa pixel array overflows"))?;
        body.get(..end)
            .ok_or_else(|| invalid("truncated Targa pixel array"))?
            .to_vec()
    };

    let top_down = descriptor & TOP_TO_BOTTOM != 0;
    let mirrored = descriptor & RIGHT_TO_LEFT != 0;
    let mut pixels = reserved(count * 4, "Targa image")?;
    for y in 0..height as usize {
        let row = if top_down { y } else { height as usize - 1 - y };
        for x in 0..width as usize {
            let column = if mirrored { width as usize - 1 - x } else { x };
            let offset = (row * width as usize + column) * unit;
            pixels.extend_from_slice(&pixel(&stored[offset..offset + unit], depth));
        }
    }
    Ok(Rgba8Image {
        width,
        height,
        pixels,
    })
}
