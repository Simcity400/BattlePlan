
use std::io;

use super::{IndexedImage, invalid, reserved};

const DIB_SIZES: [u32; 5] = [40, 52, 56, 108, 124];

fn u32_at(bytes: &[u8], offset: usize) -> io::Result<u32> {
    Ok(u32::from_le_bytes(
        bytes
            .get(offset..offset + 4)
            .ok_or_else(|| invalid("truncated BMP header"))?
            .try_into()
            .unwrap(),
    ))
}

fn u16_at(bytes: &[u8], offset: usize) -> io::Result<u16> {
    Ok(u16::from_le_bytes(
        bytes
            .get(offset..offset + 2)
            .ok_or_else(|| invalid("truncated BMP header"))?
            .try_into()
            .unwrap(),
    ))
}

struct Header {
    width: u32,
    height: u32,
    top_down: bool,
    pixels: usize,
    row_bytes: usize,
    stride: usize,
    palette: usize,
    palette_entries: usize,
}


pub fn rgb_dimensions_prefix(prefix: &[u8], length: u64) -> io::Result<[u32; 2]> {
    let header = header(prefix, 24)?;
    let total = header
        .stride
        .checked_mul(header.height as usize)
        .and_then(|bytes| bytes.checked_add(header.pixels))
        .ok_or_else(|| invalid("BMP pixel storage overflows"))?;
    if total as u64 > length {
        return Err(invalid("truncated BMP pixel array"));
    }
    Ok([header.width, header.height])
}

fn header(input: &[u8], bits: u16) -> io::Result<Header> {
    if input.get(..2) != Some(b"BM") {
        return Err(invalid("file does not start with the BMP magic"));
    }
    let pixels = usize::try_from(u32_at(input, 10)?)
        .map_err(|_| invalid("BMP pixel offset exceeds address space"))?;
    let dib_size = u32_at(input, 14)?;
    if !DIB_SIZES.contains(&dib_size) {
        return Err(invalid(format!(
            "unsupported BMP DIB header size {dib_size}"
        )));
    }
    let dib_end = 14 + dib_size as usize;
    if dib_end > pixels || dib_end > input.len() {
        return Err(invalid(
            "BMP needs a complete DIB header before its color table",
        ));
    }
    let signed_width = u32_at(input, 18)? as i32;
    let signed_height = u32_at(input, 22)? as i32;
    if signed_width <= 0 || signed_height == 0 || signed_height == i32::MIN {
        return Err(invalid(
            "BMP dimensions must be nonzero and width must be positive",
        ));
    }
    if u16_at(input, 26)? != 1 {
        return Err(invalid("BMP must have exactly one plane"));
    }
    let stored_bits = u16_at(input, 28)?;
    if stored_bits != bits {
        return Err(invalid(format!(
            "BMP has {stored_bits}-bit pixels where {bits}-bit were required"
        )));
    }
    if u32_at(input, 30)? != 0 {
        return Err(invalid("BMP must use BI_RGB, uncompressed pixels"));
    }
    let width = signed_width as u32;
    let height = signed_height.unsigned_abs();
    let row_bits = (width as usize)
        .checked_mul(usize::from(bits))
        .ok_or_else(|| invalid("BMP row size overflows"))?;
    let stride = row_bits
        .checked_add(31)
        .map(|bits| bits / 32 * 4)
        .ok_or_else(|| invalid("BMP row stride overflows"))?;
    let declared = u32_at(input, 46)? as usize;
    if declared > 256 {
        return Err(invalid(format!(
            "BMP color table declares {declared} entries, more than 256"
        )));
    }
    let available = (pixels - dib_end) / 4;
    let palette_entries = match declared {
        0 if bits <= 8 => (1_usize << bits).min(available),
        0 => 0,
        count => count,
    };
    if palette_entries > available {
        return Err(invalid(
            "BMP color table does not fit before the pixel array",
        ));
    }
    Ok(Header {
        width,
        height,
        top_down: signed_height < 0,
        pixels,
        row_bytes: row_bits.div_ceil(8),
        stride,
        palette: dib_end,
        palette_entries,
    })
}

impl Header {
    fn rows<'a>(&self, input: &'a [u8]) -> io::Result<Vec<&'a [u8]>> {
        let total = self
            .stride
            .checked_mul(self.height as usize)
            .and_then(|bytes| bytes.checked_add(self.pixels))
            .ok_or_else(|| invalid("BMP pixel storage overflows"))?;
        if total > input.len() {
            return Err(invalid("truncated BMP pixel array"));
        }
        Ok((0..self.height as usize)
            .map(|y| {
                let stored = if self.top_down {
                    y
                } else {
                    self.height as usize - 1 - y
                };
                let start = self.pixels + stored * self.stride;
                &input[start..start + self.row_bytes]
            })
            .collect())
    }

    fn count(&self) -> io::Result<usize> {
        (self.width as usize)
            .checked_mul(self.height as usize)
            .ok_or_else(|| invalid("BMP pixel count overflows"))
    }
}

pub fn decode_indexed(input: &[u8]) -> io::Result<IndexedImage> {
    let header = header(input, 8)?;
    let mut palette = [[0_u8; 4]; 256];
    for (index, entry) in palette.iter_mut().take(header.palette_entries).enumerate() {
        let start = header.palette + index * 4;
        let stored = input
            .get(start..start + 4)
            .ok_or_else(|| invalid("truncated BMP color table"))?;
        *entry = [stored[2], stored[1], stored[0], 255];
    }
    let mut indices = reserved(header.count()?, "BMP index image")?;
    for row in header.rows(input)? {
        indices.extend_from_slice(row);
    }
    Ok(IndexedImage {
        width: header.width,
        height: header.height,
        indices: indices.into(),
        palette,
    })
}

