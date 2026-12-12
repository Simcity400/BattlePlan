pub(crate) struct Piece<T> {
    pub start: i32,
    pub end: Option<i32>,
    pub first: bool,
    pub last: bool,
    pub reading: Option<T>,
}

pub(crate) fn pieces<T: Copy>(start: i32, end: Option<i32>, reads: &[(i32, i32, T)], hour: i32) -> Vec<Piece<T>> {
    let reach = end.unwrap_or(hour);
    let mut cuts: Vec<(i32, i32, T)> = reads.iter().filter_map(|&(a, z, reading)| (a.max(start) <= z.min(reach)).then_some((a.max(start), z.min(reach), reading))).collect();
    cuts.sort_unstable_by_key(|&(a, _, _)| a);
    let mut out: Vec<(i32, i32, Option<T>)> = Vec::new();
    let mut from = start;
    for (a, z, reading) in cuts {
        if a > from {
            out.push((from, a - 1, None));
        }
        if z >= a.max(from) {
            out.push((a.max(from), z, Some(reading)));
        }
        from = from.max(z.saturating_add(1));
    }
    if from <= reach {
        out.push((from, reach, None));
    }
    let n = out.len();
    out.into_iter()
        .enumerate()
        .map(|(k, (a, z, reading))| Piece { start: a, end: (k + 1 < n || end.is_some()).then_some(z), first: k == 0, last: k + 1 == n, reading })
        .collect()
}
