use timeline::Span;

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
