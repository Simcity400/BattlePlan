use std::io;

use recording_format::envelope::SectionKind;
use recording_format::writer::cycle::{chain_link, chained_body};
use recording_format::{FileWriter, RecordingFile, Refused, Sink};

pub const RECORDS: &str = "recorder.records";

pub fn append<S: Sink>(file: &mut FileWriter<S>, chunk: &[u8]) -> io::Result<()> {
    let body = chained_body(file.named_extent(RECORDS), chunk);
    file.named(RECORDS, &body)
}

pub fn read(file: &RecordingFile) -> Result<Vec<Vec<u8>>, Refused> {
    let Some(latest) = file.named(RECORDS)? else { return Ok(Vec::new()) };
    let mut chunks = Vec::new();
    let mut body = latest;
    loop {
        let (previous, chunk) = chain_link(&body)?;
        chunks.push(chunk.to_vec());
        let Some(extent) = previous else { break };
        let raw = file.section(&extent)?;
        match raw.split_first() {
            Some((&tag, rest)) if tag == SectionKind::Named.tag() => body = rest.to_vec(),
            _ => return Err(Refused::Damaged { what: "the recorder's records", detail: format!("link to a section at {} that is not theirs", extent.offset) }),
        }
    }
    chunks.reverse();
    Ok(chunks)
}
