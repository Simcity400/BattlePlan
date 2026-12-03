use std::io;

use recording_format::envelope::SectionKind;
use recording_format::{Codec, Extent, FileWriter, RecordingFile, Refused, Sink};

pub const RECORDS: &str = "recorder.records";

const EXTENT_BYTES: usize = 8 + 4 + 4 + 1 + 8;

fn codec_tag(codec: Codec) -> u8 {
    match codec {
        Codec::Packed => 0,
        Codec::Lz4 => 1,
        Codec::Zstd => 2,
    }
}

fn codec_of(tag: u8) -> Option<Codec> {
    match tag {
        0 => Some(Codec::Packed),
        1 => Some(Codec::Lz4),
        2 => Some(Codec::Zstd),
        _ => None,
    }
}

fn damaged(detail: impl Into<String>) -> Refused {
    Refused::Damaged { what: "the recorder's records", detail: detail.into() }
}

pub fn append<S: Sink>(file: &mut FileWriter<S>, chunk: &[u8]) -> io::Result<()> {
    let mut body = Vec::with_capacity(1 + EXTENT_BYTES + chunk.len());
    match file.named_extent(RECORDS) {
        None => body.push(0),
        Some(extent) => {
            body.push(1);
            body.extend_from_slice(&extent.offset.to_le_bytes());
            body.extend_from_slice(&extent.stored.to_le_bytes());
            body.extend_from_slice(&extent.raw.to_le_bytes());
            body.push(codec_tag(extent.codec));
            body.extend_from_slice(&extent.check.to_le_bytes());
        }
    }
    body.extend_from_slice(chunk);
    file.named(RECORDS, &body)
}

fn split(body: &[u8]) -> Result<(Option<Extent>, &[u8]), Refused> {
    let (&flag, rest) = body.split_first().ok_or_else(|| damaged("hold an empty link"))?;
    if flag == 0 {
        return Ok((None, rest));
    }
    if rest.len() < EXTENT_BYTES {
        return Err(damaged("hold a link cut short"));
    }
    let word = |at: usize, bytes: usize| -> u64 {
        let mut held = [0u8; 8];
        held[..bytes].copy_from_slice(&rest[at..at + bytes]);
        u64::from_le_bytes(held)
    };
    let codec = codec_of(rest[16]).ok_or_else(|| damaged(format!("name codec {}", rest[16])))?;
    let extent = Extent { offset: word(0, 8), stored: word(8, 4) as u32, raw: word(12, 4) as u32, codec, check: word(17, 8) };
    Ok((Some(extent), &rest[EXTENT_BYTES..]))
}

pub(crate) fn chain_after(file: &RecordingFile, latest: Extent, done: impl Fn(&Extent) -> bool) -> Result<Vec<Vec<u8>>, Refused> {
    let mut chunks = Vec::new();
    let mut next = Some(latest);
    while let Some(extent) = next {
        let raw = file.section(&extent)?;
        let body = match raw.split_first() {
            Some((&tag, rest)) if tag == SectionKind::Named.tag() => rest,
            _ => return Err(damaged(format!("link to a section at {} that is not theirs", extent.offset))),
        };
        let (previous, chunk) = split(body)?;
        chunks.push(chunk.to_vec());
        next = previous.filter(|link| !done(link));
    }
    chunks.reverse();
    Ok(chunks)
}

pub fn read(file: &RecordingFile) -> Result<Vec<Vec<u8>>, Refused> {
    let Some(latest) = file.named(RECORDS)? else { return Ok(Vec::new()) };
    let mut chunks = Vec::new();
    let mut body = latest;
    loop {
        let (previous, chunk) = split(&body)?;
        chunks.push(chunk.to_vec());
        let Some(extent) = previous else { break };
        let raw = file.section(&extent)?;
        match raw.split_first() {
            Some((&tag, rest)) if tag == SectionKind::Named.tag() => body = rest.to_vec(),
            _ => return Err(damaged(format!("link to a section at {} that is not theirs", extent.offset))),
        }
    }
    chunks.reverse();
    Ok(chunks)
}
