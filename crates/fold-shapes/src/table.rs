use std::collections::{BTreeMap, BTreeSet};

use crate::encode::{Encode, put_hour, put_i64, put_len};
use crate::points::{Hour, Points};

#[derive(Clone, Debug, PartialEq)]
pub struct Table<K, C, A> {
    pub attrs: A,
    pub rows: Vec<(K, Vec<C>)>,
}

pub trait Numeric: Clone + PartialEq + std::fmt::Debug {
    type Rest: Clone + PartialEq + std::fmt::Debug;

    fn split(&self) -> Option<(i64, Self::Rest)>;

    fn join(number: i64, rest: &Self::Rest) -> Self;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Points,
    Totals { slice: Hour },
}

#[derive(Clone, Debug, PartialEq)]
enum Status<C: Numeric> {
    Number(C::Rest),
    Other(C),
}

#[derive(Clone, Debug)]
struct Total<C: Numeric> {
    status: Points<Status<C>>,
    snapshots: Points<i64>,
    increments: Vec<(Hour, i64)>,
    now: i64,
}

#[derive(Clone, Debug)]
enum Store<C: Numeric> {
    Points(Points<C>),
    Total(Total<C>),
}

impl<C: Numeric> Store<C> {
    fn new(mode: Mode) -> Self {
        match mode {
            Mode::Points => Store::Points(Points::default()),
            Mode::Totals { .. } => Store::Total(Total { status: Points::default(), snapshots: Points::default(), increments: Vec::new(), now: 0 }),
        }
    }

    fn push(&mut self, hour: Hour, cell: &C, slice_start: bool) -> bool {
        match self {
            Store::Points(points) => points.push(hour, cell.clone()),
            Store::Total(total) => match cell.split().filter(|(n, rest)| C::join(*n, rest) == *cell) {
                Some((number, rest)) => {
                    let mut changed = total.status.push(hour, Status::Number(rest));
                    if number != total.now {
                        if !slice_start {
                            total.increments.push((hour, number - total.now));
                        }
                        total.now = number;
                        changed = true;
                    }
                    changed
                }
                None => total.status.push(hour, Status::Other(cell.clone())),
            },
        }
    }

    fn snapshot(&mut self, hour: Hour) {
        if let Store::Total(total) = self
            && (total.now != 0 || !total.snapshots.is_empty())
        {
            total.snapshots.push(hour, total.now);
        }
    }

    fn at(&self, hour: Hour, start: Hour) -> Option<C> {
        match self {
            Store::Points(points) => points.at(hour).cloned(),
            Store::Total(total) => match total.status.at(hour)? {
                Status::Other(cell) => Some(cell.clone()),
                Status::Number(rest) => {
                    let base = total.snapshots.at(start).copied().unwrap_or(0);
                    let from = total.increments.partition_point(|&(h, _)| h <= start);
                    let to = total.increments.partition_point(|&(h, _)| h <= hour);
                    let sum: i64 = total.increments[from..to].iter().map(|&(_, step)| step).sum();
                    Some(C::join(base + sum, rest))
                }
            },
        }
    }

    fn changes(&self) -> usize {
        match self {
            Store::Points(points) => points.len(),
            Store::Total(total) => total.status.len() + total.snapshots.len() + total.increments.len(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Order {
    Fixed(Vec<u32>),
    Moving(Vec<Points<u32>>),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Breach<K> {
    pub hour: Hour,
    pub key: K,
    pub what: &'static str,
}

#[derive(Clone, Debug)]
struct Row<K, C: Numeric> {
    key: K,
    life: Points<bool>,
    width: Points<u32>,
    cells: Vec<Store<C>>,
    position: Points<u32>,
    present_since: Hour,
    last_seen: Hour,
}

pub struct TableWriter<K, C: Numeric, A> {
    mode: Mode,
    first: Option<Hour>,
    last: Hour,
    attrs: Points<A>,
    index: BTreeMap<K, u32>,
    rows: Vec<Row<K, C>>,
    present: Vec<u32>,
    edges: BTreeSet<(u32, u32)>,
    gathers: Option<Breach<K>>,
    spans: Option<Breach<K>>,
}

impl<K: Ord + Clone, C: Numeric, A: Clone + PartialEq> TableWriter<K, C, A> {
    pub fn new(mode: Mode) -> Self {
        Self { mode, first: None, last: 0, attrs: Points::default(), index: BTreeMap::new(), rows: Vec::new(), present: Vec::new(), edges: BTreeSet::new(), gathers: None, spans: None }
    }

    pub fn slice_start(&self, hour: Hour) -> bool {
        match (self.mode, self.first) {
            (Mode::Totals { slice }, Some(first)) => (hour - first).rem_euclid(slice.max(1)) == 0,
            _ => false,
        }
    }

    pub fn push(&mut self, hour: Hour, table: &Table<K, C, A>) -> usize {
        let first = *self.first.get_or_insert(hour);
        assert!(hour == first || hour > self.last, "a table form is written in hour order: {hour} after {}", self.last);
        let prev = self.last;
        self.last = hour;
        let mut points = 0usize;
        let slice_start = self.slice_start(hour);
        points += usize::from(self.attrs.push(hour, table.attrs.clone()));
        let mut now = Vec::with_capacity(table.rows.len());
        for (position, (key, cells)) in table.rows.iter().enumerate() {
            let at = match self.index.get(key) {
                Some(&at) => at,
                None => {
                    let at = u32::try_from(self.rows.len()).expect("fewer than 2^32 rows");
                    self.index.insert(key.clone(), at);
                    self.rows.push(Row { key: key.clone(), life: Points::default(), width: Points::default(), cells: Vec::new(), position: Points::default(), present_since: hour, last_seen: hour });
                    at
                }
            };
            now.push(at);
            let mode = self.mode;
            let row = &mut self.rows[at as usize];
            points += usize::from(row.life.push(hour, true));
            points += usize::from(row.width.push(hour, u32::try_from(cells.len()).expect("fewer than 2^32 cells")));
            row.position.push(hour, u32::try_from(position).expect("fewer than 2^32 rows"));
            while row.cells.len() < cells.len() {
                row.cells.push(Store::new(mode));
            }
            let mut changed = false;
            for (store, cell) in row.cells.iter_mut().zip(cells) {
                let moved = store.push(hour, cell, slice_start);
                points += usize::from(moved);
                changed |= moved;
            }
            if row.last_seen != prev || hour == first {
                row.present_since = hour;
            }
            row.last_seen = hour;
            if changed && hour > row.present_since && self.spans.is_none() {
                self.spans = Some(Breach { hour, key: key.clone(), what: "a row's cells changed while it stayed present" });
            }
        }
        if now != self.present {
            for pair in now.windows(2) {
                self.edges.insert((pair[0], pair[1]));
            }
            let alive: BTreeSet<u32> = now.iter().copied().collect();
            for &gone in self.present.iter().filter(|at| !alive.contains(at)) {
                points += usize::from(self.rows[gone as usize].life.push(hour, false));
            }
            if !now.is_empty() && alive.len() < self.rows.len() && self.gathers.is_none()
                && let Some(row) = self.rows.iter().enumerate().find(|(at, _)| !alive.contains(&(*at as u32))).map(|(_, row)| row)
            {
                self.gathers = Some(Breach { hour, key: row.key.clone(), what: "a row born earlier is absent at an hour the table holds rows" });
            }
            self.present = now;
        }
        if slice_start {
            for row in &mut self.rows {
                for store in &mut row.cells {
                    store.snapshot(hour);
                }
            }
        }
        points
    }

    fn fixed_order(&self) -> Option<Vec<u32>> {
        let n = self.rows.len();
        let mut incoming = vec![0usize; n];
        let mut outgoing: Vec<Vec<u32>> = vec![Vec::new(); n];
        for &(a, b) in &self.edges {
            if a == b {
                return None;
            }
            incoming[b as usize] += 1;
            outgoing[a as usize].push(b);
        }
        let mut ready: BTreeSet<u32> = (0..n).filter(|&at| incoming[at] == 0).map(|at| at as u32).collect();
        let mut rank = vec![0u32; n];
        let mut next = 0u32;
        while let Some(at) = ready.pop_first() {
            rank[at as usize] = next;
            next += 1;
            for &to in &outgoing[at as usize] {
                incoming[to as usize] -= 1;
                if incoming[to as usize] == 0 {
                    ready.insert(to);
                }
            }
        }
        (next as usize == n).then_some(rank)
    }

    pub fn finish(self) -> TableForm<K, C, A> {
        let order = match self.fixed_order() {
            Some(rank) => Order::Fixed(rank),
            None => Order::Moving(self.rows.iter().map(|row| row.position.clone()).collect()),
        };
        let first = self.first.unwrap_or(0);
        TableForm {
            mode: self.mode,
            first,
            last: self.last,
            attrs: self.attrs,
            rows: self.rows.into_iter().map(|row| FormRow { key: row.key, life: row.life, width: row.width, cells: row.cells }).collect(),
            order,
            gathers: self.gathers,
            spans: self.spans,
        }
    }
}

#[derive(Clone, Debug)]
struct FormRow<K, C: Numeric> {
    key: K,
    life: Points<bool>,
    width: Points<u32>,
    cells: Vec<Store<C>>,
}

#[derive(Clone, Debug)]
pub struct TableForm<K, C: Numeric, A> {
    mode: Mode,
    first: Hour,
    last: Hour,
    attrs: Points<A>,
    rows: Vec<FormRow<K, C>>,
    order: Order,
    gathers: Option<Breach<K>>,
    spans: Option<Breach<K>>,
}

impl<K: Ord + Clone, C: Numeric, A: Clone + PartialEq> TableForm<K, C, A> {
    pub fn write(mode: Mode, hours: impl IntoIterator<Item = (Hour, Table<K, C, A>)>) -> Self {
        let mut writer = TableWriter::new(mode);
        for (hour, table) in hours {
            writer.push(hour, &table);
        }
        writer.finish()
    }

    pub fn first(&self) -> Hour {
        self.first
    }

    pub fn last(&self) -> Hour {
        self.last
    }

    pub fn at(&self, hour: Hour) -> Option<Table<K, C, A>> {
        if hour < self.first || hour > self.last {
            return None;
        }
        let start = match self.mode {
            Mode::Points => hour,
            Mode::Totals { slice } => self.first + (hour - self.first).div_euclid(slice.max(1)) * slice.max(1),
        };
        let attrs = self.attrs.at(hour)?.clone();
        let mut live: Vec<(u32, usize)> = Vec::new();
        for (at, row) in self.rows.iter().enumerate() {
            if row.life.at(hour) == Some(&true) {
                let place = match &self.order {
                    Order::Fixed(rank) => rank[at],
                    Order::Moving(positions) => *positions[at].at(hour)?,
                };
                live.push((place, at));
            }
        }
        live.sort_unstable();
        let rows = live
            .into_iter()
            .map(|(_, at)| {
                let row = &self.rows[at];
                let width = row.width.at(hour).copied().unwrap_or(0) as usize;
                let cells = row.cells[..width].iter().map(|store| store.at(hour, start)).collect::<Option<Vec<C>>>()?;
                Some((row.key.clone(), cells))
            })
            .collect::<Option<Vec<_>>>()?;
        Some(Table { attrs, rows })
    }

    pub fn order_fixed(&self) -> bool {
        matches!(self.order, Order::Fixed(_))
    }

    pub fn gathers(&self) -> Result<(), &Breach<K>> {
        self.gathers.as_ref().map_or(Ok(()), Err)
    }

    pub fn spans(&self) -> Result<(), &Breach<K>> {
        self.spans.as_ref().map_or(Ok(()), Err)
    }

    pub fn rows(&self) -> usize {
        self.rows.len()
    }

    pub fn changes(&self) -> usize {
        let order = match &self.order {
            Order::Fixed(rank) => rank.len(),
            Order::Moving(positions) => positions.iter().map(Points::len).sum(),
        };
        self.attrs.len() + order + self.rows.iter().map(|row| row.life.len() + row.width.len() + row.cells.iter().map(Store::changes).sum::<usize>()).sum::<usize>()
    }
}

impl<C: Numeric + Encode> Encode for Store<C>
where
    C::Rest: Encode,
{
    fn encode(&self, out: &mut Vec<u8>) {
        match self {
            Store::Points(points) => points.encode(out),
            Store::Total(total) => {
                put_len(out, total.status.len());
                let mut last = 0;
                for (hour, status) in total.status.iter() {
                    put_hour(out, hour - last);
                    last = hour;
                    match status {
                        Status::Number(rest) => {
                            out.push(0);
                            rest.encode(out);
                        }
                        Status::Other(cell) => {
                            out.push(1);
                            cell.encode(out);
                        }
                    }
                }
                total.snapshots.encode(out);
                put_len(out, total.increments.len());
                let mut last = 0;
                for &(hour, step) in &total.increments {
                    put_hour(out, hour - last);
                    last = hour;
                    put_i64(out, step);
                }
            }
        }
    }
}

impl<K: Encode, C: Numeric + Encode, A: Encode> Encode for TableForm<K, C, A>
where
    C::Rest: Encode,
{
    fn encode(&self, out: &mut Vec<u8>) {
        put_hour(out, self.first);
        put_hour(out, self.last);
        self.attrs.encode(out);
        match &self.order {
            Order::Fixed(rank) => {
                out.push(0);
                rank.encode(out);
            }
            Order::Moving(positions) => {
                out.push(1);
                positions.encode(out);
            }
        }
        put_len(out, self.rows.len());
        for row in &self.rows {
            row.key.encode(out);
            row.life.encode(out);
            row.width.encode(out);
            put_len(out, row.cells.len());
            for store in &row.cells {
                store.encode(out);
            }
        }
    }
}
