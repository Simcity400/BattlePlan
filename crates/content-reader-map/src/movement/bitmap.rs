
use std::{borrow::Cow, io};

use content_reader_parser::fields::invalid;

pub(crate) struct NativeBitmap<'a> {
    pub width: usize,
    pub height: usize,
    pub bits: u16,
    pub components: usize,
    pitch: usize,
    bytes: Cow<'a, [u8]>,
}

impl<'a> NativeBitmap<'a> {
    pub(crate) fn decode(data: &'a [u8]) -> io::Result<Self> {
        let head = data
            .get(..54)
            .ok_or_else(|| invalid("BMP is shorter than the native 54-byte header"))?;
        if &head[..2] != b"BM" {
            return Err(invalid("BMP has no BM signature"));
        }
        let word = |at: usize| i32::from_le_bytes(head[at..at + 4].try_into().unwrap());
        let (width, height) = (word(18), word(22));
        let bits = u16::from_le_bytes(head[28..30].try_into().unwrap());
        let components: i64 = match bits {
            1 | 8 => 1,
            16 => 2,
            24 => 3,
            _ => {
                return Err(invalid(format!(
                    "the native map loader rejects {bits}-bit BMP"
                )));
            }
        };
        if word(30) != 0 {
            return Err(invalid(
                "the native map loader does not decode compressed BMP rows",
            ));
        }
        if width <= 0 || height <= 0 {
            return Err(invalid(format!(
                "the native map layout of a {width}x{height} BMP is unsettled"
            )));
        }
        let row = i64::from(width) * components;
        let pitch = if bits == 1 { row >> 3 } else { row };
        let padded = if bits == 1 {
            (row + 3) >> 3
        } else {
            (row + 3) & !3
        };
        let advance = if pitch < 1 { padded } else { pitch };
        let stored = || {
            let allocation = pitch.checked_mul(i64::from(height))?.checked_add(7)?;
            let written = advance.checked_mul(i64::from(height - 1))?.checked_add(padded)?;
            (allocation <= i64::from(i32::MAX) && allocation >= written).then_some(written)
        };
        let written = stored().ok_or_else(|| invalid(format!("a {width}x{height} {bits}-bit BMP exceeds the native row storage")))?;
        let start = if bits == 24 {
            54
        } else {
            u32::from_le_bytes(head[10..14].try_into().unwrap()) as usize
        };
        let (advance, padded, height) = (advance as usize, padded as usize, height as usize);
        if start + padded * height > data.len() {
            return Err(invalid("BMP is short of its native pixel rows"));
        }
        if bits == 24 || padded == advance {
            return Ok(Self {
                width: width as usize,
                height,
                bits,
                components: components as usize,
                pitch: padded,
                bytes: Cow::Borrowed(&data[start..start + padded * height]),
            });
        }
        let mut bytes = vec![0; written as usize];
        if padded > 0 {
            for y in 0..height {
                let source = start + y * padded;
                bytes[y * advance..y * advance + padded]
                    .copy_from_slice(&data[source..source + padded]);
            }
        }
        Ok(Self {
            width: width as usize,
            height,
            bits,
            components: components as usize,
            pitch: advance,
            bytes: Cow::Owned(bytes),
        })
    }

    pub(crate) fn stores_rows(&self) -> bool {
        self.pitch != 0
    }

    pub(crate) fn require_rgb(&self) -> io::Result<()> {
        let last = (self.height - 1)
            .checked_mul(self.pitch)
            .and_then(|row| (self.width - 1).checked_mul(self.components)?.checked_add(row))
            .and_then(|at| at.checked_add(3));
        match last {
            Some(end) if end <= self.bytes.len() => Ok(()),
            _ => Err(invalid("pixel reads outside the native bitmap storage")),
        }
    }

    pub(crate) fn byte(&self, x: usize, y: usize) -> io::Result<u8> {
        self.bytes
            .get(y * self.pitch + x * self.components)
            .copied()
            .ok_or_else(|| invalid("pixel reads outside the native bitmap storage"))
    }

    pub(crate) fn row(&self, y: usize) -> &[u8] {
        let start = y * self.pitch;
        &self.bytes[start..start + (self.width - 1) * self.components + 3]
    }
}
