use std::collections::BTreeMap;

use crate::encode::{Encode, put_hour, put_len};
use crate::points::{Hour, Points};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Open<K, P, D> {
    pub light: D,
    pub open: Vec<(K, P, bool)>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Span<P> {
    pub from: Hour,
    pub to: Option<Hour>,
    pub value: P,
    pub began: bool,
}

#[derive(Clone, Debug)]
pub struct SpanForm<K, P, D> {
    first: Hour,
    last: Hour,
    light: Points<D>,
    spans: BTreeMap<K, Vec<Span<P>>>,
}

pub(crate) struct SpanWriter<K, P, D> {
    form: SpanForm<K, P, D>,
    started: bool,
    open: BTreeMap<K, P>,
}

impl<K: Ord + Clone, P: Clone + PartialEq, D: Clone + PartialEq> SpanWriter<K, P, D> {
    pub fn new() -> Self {
        Self { form: SpanForm { first: 0, last: 0, light: Points::default(), spans: BTreeMap::new() }, started: false, open: BTreeMap::new() }
    }

    pub fn push(&mut self, hour: Hour, state: &Open<K, P, D>) -> usize {
        let mut points = 0usize;
        if self.started {
            assert!(hour > self.form.last, "a span form is written in hour order");
        } else {
            self.form.first = hour;
            self.started = true;
        }
        self.form.last = hour;
        self.form.light.push(hour, state.light.clone());
        let mut now: BTreeMap<K, P> = BTreeMap::new();
        for (key, value, began) in &state.open {
            let continues = !began && self.open.get(key) == Some(value);
            if !continues {
                if self.open.contains_key(key) {
                    close(&mut self.form.spans, key, hour);
                    points += 1;
                }
                points += 1;
                self.form.spans.entry(key.clone()).or_default().push(Span { from: hour, to: None, value: value.clone(), began: *began });
            }
            now.insert(key.clone(), value.clone());
        }
        for key in self.open.keys().filter(|key| !now.contains_key(*key)) {
            close(&mut self.form.spans, key, hour);
            points += 1;
        }
        self.open = now;
        points
    }

    pub fn finish(self) -> SpanForm<K, P, D> {
        self.form
    }
}

impl<K: Ord + Clone, P: Clone + PartialEq, D: Clone + PartialEq> Default for SpanWriter<K, P, D> {
    fn default() -> Self {
        Self::new()
    }
}

fn close<K: Ord, P>(spans: &mut BTreeMap<K, Vec<Span<P>>>, key: &K, hour: Hour) {
    if let Some(span) = spans.get_mut(key).and_then(|list| list.last_mut()) {
        span.to = Some(hour);
    }
}

impl<K: Ord + Clone, P: Clone + PartialEq, D: Clone + PartialEq> SpanForm<K, P, D> {
    pub fn write(hours: impl IntoIterator<Item = (Hour, Open<K, P, D>)>) -> Self {
        let mut writer = SpanWriter::new();
        for (hour, state) in hours {
            writer.push(hour, &state);
        }
        writer.finish()
    }

    pub fn first(&self) -> Hour {
        self.first
    }

    pub fn last(&self) -> Hour {
        self.last
    }

    pub fn holding(&self, key: &K, hour: Hour) -> Option<&Span<P>> {
        let list = self.spans.get(key)?;
        let at = list.partition_point(|span| span.from <= hour).checked_sub(1)?;
        let span = &list[at];
        span.to.is_none_or(|to| hour < to).then_some(span)
    }

    pub fn at(&self, hour: Hour) -> Option<Open<K, P, D>> {
        if hour < self.first || hour > self.last {
            return None;
        }
        let light = self.light.at(hour)?.clone();
        let open = self.spans.keys().filter_map(|key| self.holding(key, hour).map(|span| (key.clone(), span.value.clone(), span.began && span.from == hour))).collect();
        Some(Open { light, open })
    }

    pub fn open_at(&self, hour: Hour) -> Vec<(&K, &Span<P>)> {
        self.spans.keys().filter_map(|key| self.holding(key, hour).map(|span| (key, span))).collect()
    }

    pub fn light(&self, hour: Hour) -> Option<&D> {
        self.light.at(hour)
    }

    pub fn spans(&self) -> impl Iterator<Item = (&K, &Span<P>)> {
        self.spans.iter().flat_map(|(key, list)| list.iter().map(move |span| (key, span)))
    }

    pub fn changes(&self) -> usize {
        self.light.len() + self.spans.values().map(Vec::len).sum::<usize>()
    }
}

impl<K: Encode, P: Encode, D: Encode> Encode for SpanForm<K, P, D> {
    fn encode(&self, out: &mut Vec<u8>) {
        put_hour(out, self.first);
        put_hour(out, self.last);
        self.light.encode(out);
        put_len(out, self.spans.len());
        for (key, list) in &self.spans {
            key.encode(out);
            put_len(out, list.len());
            let mut last = self.first;
            for span in list {
                put_hour(out, span.from - last);
                put_hour(out, span.to.map_or(-1, |to| to - span.from));
                last = span.from;
                span.value.encode(out);
                span.began.encode(out);
            }
        }
    }
}
