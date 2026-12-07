use timeline::Span;
use crate::live::Revision;

pub const CHUNK_HOURS: i32 = 4320;

pub fn chunks(branch: Span) -> Vec<Span> {
    let mut out = Vec::new();
    let mut start = i64::from(branch.first());
    loop {
        let end = (start.div_euclid(i64::from(CHUNK_HOURS)) + 1) * i64::from(CHUNK_HOURS) - 1;
        let last = end.min(i64::from(branch.last()));
        let (Ok(first), Ok(last)) = (i32::try_from(start), i32::try_from(last)) else { break };
        out.extend(Span::new(first, last));
        if last == branch.last() {
            break;
        }
        start = i64::from(last) + 1;
    }
    out
}

pub fn chunk_of(chunks: &[Span], hour: i32) -> Option<usize> {
    let at = chunks.partition_point(|span| span.last() < hour);
    chunks.get(at).filter(|span| span.contains(hour)).map(|_| at)
}

pub fn revision_identity(revision: Revision) -> Vec<u8> {
    const IDENTITY_DOMAIN: &[u8] = b"battleplan-recording-revision/v3";
    let mut out = Vec::with_capacity(IDENTITY_DOMAIN.len() + 32);
    out.extend_from_slice(IDENTITY_DOMAIN);
    out.extend_from_slice(&revision.number.to_le_bytes());
    out.extend_from_slice(&revision.length.to_le_bytes());
    out.extend_from_slice(&revision.root);
    out
}
