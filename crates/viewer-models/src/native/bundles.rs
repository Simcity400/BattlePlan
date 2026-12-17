use std::collections::HashMap;

pub(super) const RUN: usize = 64;

pub(super) const STILL: u32 = 8;

pub(super) struct Run<B> {
    pub start: usize,
    pub ids: Vec<u64>,
    pub reference: u32,
    pub still: u32,
    pub bundle: Option<B>,
}

impl<B> Run<B> {
    pub fn end(&self) -> usize {
        self.start + self.ids.len()
    }
}

pub(super) fn plan<B>(old: Vec<Run<B>>, draws: &[(u64, u32)]) -> Vec<Run<B>> {
    let mut old: HashMap<u64, Run<B>> = old
        .into_iter()
        .filter_map(|run| run.ids.first().copied().map(|id| (id, run)))
        .collect();
    let mut runs = Vec::new();
    let mut at = 0;
    while at < draws.len() {
        if let Some(run) = old.remove(&draws[at].0) {
            let end = at + run.ids.len();
            if end <= draws.len()
                && draws[at..end]
                    .iter()
                    .map(|(id, _)| *id)
                    .eq(run.ids.iter().copied())
            {
                runs.push(Run { start: at, ..run });
                at = end;
                continue;
            }
        }
        let reference = draws[at].1;
        let mut end = at + 1;
        while end < draws.len()
            && end - at < RUN
            && draws[end].1 == reference
            && !old.contains_key(&draws[end].0)
        {
            end += 1;
        }
        runs.push(Run {
            start: at,
            ids: draws[at..end].iter().map(|(id, _)| *id).collect(),
            reference,
            still: 0,
            bundle: None,
        });
        at = end;
    }
    runs
}
