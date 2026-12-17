
use std::{fmt, ops::Range};

const FORMAT_PCM: u16 = 1;
const FORMAT_FLOAT: u16 = 3;
const FORMAT_ALAW: u16 = 6;
const FORMAT_MULAW: u16 = 7;
const FORMAT_EXTENSIBLE: u16 = 0xfffe;
const FORMAT_MS_ADPCM: u16 = 2;
const FORMAT_IMA_ADPCM: u16 = 0x11;
const SUBTYPE_TAGS: [u16; 6] = [
    FORMAT_PCM,
    FORMAT_MS_ADPCM,
    FORMAT_FLOAT,
    FORMAT_ALAW,
    FORMAT_MULAW,
    FORMAT_IMA_ADPCM,
];
const SUBTYPE_TAIL: [u8; 14] = [0, 0, 0, 0, 0x10, 0, 0x80, 0, 0, 0xaa, 0, 0x38, 0x9b, 0x71];

pub const DIVBY32768: f32 = 1.0 / 32_768.0;
const DIVBY128: f32 = 1.0 / 128.0;
const DIVBY8388607: f32 = 0.000_000_119_209_3;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    U8,
    S16,
    S32,
    F32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Pcm {
    pub rate: u32,
    pub channels: u16,
    pub format: Format,
    pub samples: Vec<f32>,
}

impl Pcm {
    pub fn frames(&self) -> usize {
        self.samples.len() / usize::from(self.channels.max(1))
    }

    pub fn frame(&self, index: usize) -> [f32; 2] {
        match self.channels {
            1 => {
                let value = self.samples[index];
                [value, value]
            }
            _ => {
                let base = index * usize::from(self.channels);
                [self.samples[base], self.samples[base + 1]]
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    NotWave,
    Truncated,
    MissingFormat,
    MissingData,
    FormatAfterData,
    ExtensibleHeader,
    Subtype([u8; 16]),
    Encoding {
        tag: u16,
        bits: u16,
    },
    BlockAlign {
        block: u16,
        channels: u16,
        bits: u16,
    },
    Adpcm(String),
    Channels(u16),
    Rate(u32),
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotWave => write!(f, "not a RIFF WAVE file"),
            Self::Truncated => write!(f, "truncated WAVE chunk"),
            Self::MissingFormat => write!(f, "WAVE file without a format chunk"),
            Self::MissingData => write!(f, "WAVE file without a data chunk"),
            Self::FormatAfterData => write!(f, "WAVE format chunk after its data chunk"),
            Self::ExtensibleHeader => write!(f, "extensible WAVE format chunk too short"),
            Self::Subtype(guid) => {
                let word = |at: usize| u16::from_le_bytes([guid[at], guid[at + 1]]);
                write!(
                    f,
                    "unsupported WAVE extensible subtype {:08x}-{:04x}-{:04x}-",
                    u32::from_le_bytes([guid[0], guid[1], guid[2], guid[3]]),
                    word(4),
                    word(6)
                )?;
                for (index, byte) in guid[8..].iter().enumerate() {
                    if index == 2 {
                        write!(f, "-")?;
                    }
                    write!(f, "{byte:02x}")?;
                }
                Ok(())
            }
            Self::Encoding { tag, bits } => {
                write!(f, "unsupported WAVE encoding {tag:#06x} at {bits} bits")
            }
            Self::BlockAlign {
                block,
                channels,
                bits,
            } => write!(
                f,
                "unsupported WAVE block alignment {block} for {channels} channels at {bits} bits"
            ),
            Self::Adpcm(why) => write!(f, "undecodable ADPCM WAVE ({why})"),
            Self::Channels(channels) => write!(f, "unsupported WAVE channel count {channels}"),
            Self::Rate(rate) => write!(f, "unsupported WAVE sample rate {rate}"),
        }
    }
}

struct FormatChunk {
    tag: u16,
    channels: u16,
    rate: u32,
    block: u16,
    bits: u16,
}

impl FormatChunk {
    fn read(body: &[u8]) -> Result<Self, Refusal> {
        if body.len() < 16 {
            return Err(Refusal::Truncated);
        }
        let word = |offset: usize| u16::from_le_bytes([body[offset], body[offset + 1]]);
        let mut tag = word(0);
        if tag == FORMAT_EXTENSIBLE {
            if body.len() < 40 || word(16) < 22 {
                return Err(Refusal::ExtensibleHeader);
            }
            let subtype: [u8; 16] = body[24..40].try_into().expect("sixteen bytes");
            tag = SUBTYPE_TAGS
                .into_iter()
                .find(|plain| subtype[..2] == plain.to_le_bytes() && subtype[2..] == SUBTYPE_TAIL)
                .ok_or(Refusal::Subtype(subtype))?;
        }
        Ok(Self {
            tag,
            channels: word(2),
            rate: u32::from_le_bytes(body[4..8].try_into().expect("four bytes")),
            block: word(12),
            bits: word(14),
        })
    }
}

pub fn decode(bytes: &[u8]) -> Result<Pcm, Refusal> {
    if bytes.len() < 12 || &bytes[..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return Err(Refusal::NotWave);
    }
    let mut format = None;
    let mut data = None;
    let mut skipped = Vec::new();
    let mut at = 12;
    while at + 8 <= bytes.len() {
        let id = &bytes[at..at + 4];
        let size =
            u32::from_le_bytes(bytes[at + 4..at + 8].try_into().expect("four bytes")) as usize;
        let start = at + 8;
        let end = start.saturating_add(size).min(bytes.len());
        let body = &bytes[start..end];
        let next = start.saturating_add(size).saturating_add(size & 1);
        match id {
            b"fmt " if format.is_some() => skipped.push(at..next.min(bytes.len())),
            b"fmt " if data.is_some() => return Err(Refusal::FormatAfterData),
            b"fmt " => format = Some(body),
            b"data" if data.is_none() => {
                data = Some(body);
                if format.is_some() {
                    break;
                }
            }
            _ => {}
        }
        at = next;
    }
    let format = format.ok_or(Refusal::MissingFormat)?;
    let data = data.ok_or(Refusal::MissingData)?;
    let format = FormatChunk::read(format)?;
    if !matches!(format.channels, 1 | 2) {
        return Err(Refusal::Channels(format.channels));
    }
    if format.rate == 0 {
        return Err(Refusal::Rate(format.rate));
    }
    if matches!(format.tag, FORMAT_MS_ADPCM | FORMAT_IMA_ADPCM) {
        return crate::ogg::decode_wave(without(bytes, &skipped)).map_err(Refusal::Adpcm);
    }
    let width = match (format.tag, format.bits) {
        (FORMAT_PCM, 8 | 16 | 24 | 32) | (FORMAT_FLOAT, 32) | (FORMAT_ALAW | FORMAT_MULAW, 8) => {
            usize::from(format.bits / 8)
        }
        (tag, bits) => return Err(Refusal::Encoding { tag, bits }),
    };
    let sample_format = match (format.tag, width) {
        (FORMAT_PCM, 1) => Format::U8,
        (FORMAT_PCM, 3 | 4) => Format::S32,
        (FORMAT_FLOAT, _) => Format::F32,
        _ => Format::S16,
    };
    let channels = usize::from(format.channels);
    let frame_bytes = width * channels;
    let block = usize::from(format.block);
    let aligned = match format.tag {
        FORMAT_ALAW | FORMAT_MULAW => block == channels,
        _ => block != 0 && frame_bytes.is_multiple_of(block),
    };
    if !aligned {
        return Err(Refusal::BlockAlign {
            block: format.block,
            channels: format.channels,
            bits: format.bits,
        });
    }
    let frames = data.len() / frame_bytes;
    let mut samples = Vec::with_capacity(frames * channels);
    for frame in data.chunks_exact(frame_bytes) {
        for channel in 0..channels {
            let sample = &frame[channel * width..(channel + 1) * width];
            samples.push(match (format.tag, width) {
                (FORMAT_PCM, 1) => f32::from(sample[0]) * DIVBY128 - 1.0,
                (FORMAT_PCM, 2) => {
                    f32::from(i16::from_le_bytes([sample[0], sample[1]])) * DIVBY32768
                }
                (FORMAT_PCM, 3) => {
                    let value = i32::from_le_bytes([0, sample[0], sample[1], sample[2]]) >> 8;
                    value as f32 * DIVBY8388607
                }
                (FORMAT_PCM, 4) => {
                    let value = i32::from_le_bytes(sample.try_into().expect("four bytes")) >> 8;
                    value as f32 * DIVBY8388607
                }
                (FORMAT_ALAW, 1) => f32::from(alaw(sample[0])) * DIVBY32768,
                (FORMAT_MULAW, 1) => f32::from(mulaw(sample[0])) * DIVBY32768,
                (FORMAT_FLOAT, 4) => f32::from_le_bytes(sample.try_into().expect("four bytes")),
                _ => unreachable!("widths are checked above"),
            });
        }
    }
    Ok(Pcm {
        rate: format.rate,
        channels: format.channels,
        format: sample_format,
        samples,
    })
}

fn without(bytes: &[u8], chunks: &[Range<usize>]) -> Vec<u8> {
    let mut kept = Vec::with_capacity(bytes.len());
    let mut from = 0;
    for chunk in chunks {
        kept.extend_from_slice(&bytes[from..chunk.start]);
        from = chunk.end;
    }
    kept.extend_from_slice(&bytes[from..]);
    let size = u32::from_le_bytes(kept[4..8].try_into().expect("four bytes"));
    if !chunks.is_empty() && size != u32::MAX {
        let removed = u32::try_from(bytes.len() - kept.len()).unwrap_or(u32::MAX);
        kept[4..8].copy_from_slice(&size.saturating_sub(removed).to_le_bytes());
    }
    kept
}

fn alaw(byte: u8) -> i16 {
    let byte = byte ^ 0x55;
    let segment = (byte >> 4) & 7;
    let mut value = (i16::from(byte & 0x0f) << 4) + 8;
    if segment > 0 {
        value = (value + 0x100) << (segment - 1);
    }
    if byte & 0x80 != 0 { value } else { -value }
}

fn mulaw(byte: u8) -> i16 {
    const BIAS: i16 = 0x84;
    let byte = !byte;
    let value = ((i16::from(byte & 0x0f) << 3) + BIAS) << ((byte >> 4) & 7);
    if byte & 0x80 != 0 {
        BIAS - value
    } else {
        value - BIAS
    }
}

