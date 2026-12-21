use std::cmp::Ordering;
use std::sync::Arc;

use widget_data::model::Cell;
use widget_data::{Fixed, TextValue, Value};

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Sift {
    pub search: Option<Search>,
    pub keep: Vec<Keep>,
    pub order: Option<Order>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Search(Arc<str>);

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Word {
    Text(Arc<str>),
    Key(Arc<str>),
    NotApplicable(Arc<str>),
    NotRecorded,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Keep {
    pub column: u8,
    pub words: Arc<[Word]>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Order {
    pub column: u8,
    pub descending: bool,
    pub addend: Option<u8>,
    pub ranks: Option<Arc<[(i64, u32)]>>,
    pub signed: Option<Signed>,
    pub vacant: Option<Vacant>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Vacant {
    Column(u8),
    Zero,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Signed {
    pub negative: u8,
    pub positive: u8,
    pub slots: Arc<[i64]>,
}

impl Signed {
    fn negates(&self, cells: &[Cell]) -> bool {
        let held = |column: u8| matches!(cells.get(usize::from(column)), Some(Cell::Int(slot)) if self.slots.binary_search(slot).is_ok());
        held(self.negative) && !held(self.positive)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Key {
    Number(Fixed),
    Text(Arc<str>),
}

fn fold(text: &str) -> String {
    text.to_lowercase()
}

fn written(cell: &Cell) -> Option<&str> {
    match cell {
        Cell::Text(TextValue::Known(text) | TextValue::Partial { text, .. }) => Some(text.as_str()),
        _ => None,
    }
}

impl Search {
    pub fn new(text: &str) -> Option<Search> {
        let folded = fold(text.trim());
        (!folded.is_empty()).then(|| Search(Arc::from(folded)))
    }

    pub fn text(&self) -> &str {
        &self.0
    }

    pub fn finds(&self, cells: &[Cell]) -> bool {
        cells.iter().filter_map(written).any(|text| fold(text).contains(&*self.0))
    }
}

impl Word {
    fn holds(&self, cell: &Cell) -> bool {
        match (self, cell) {
            (Word::Text(word), cell) => written(cell) == Some(word),
            (Word::Key(word), Cell::Key(key)) => key.as_str() == &**word,
            (Word::NotApplicable(why), Cell::Text(TextValue::NotApplicable(held)) | Cell::Value(Value::NotApplicable(held))) => held.as_str() == &**why,
            (Word::NotRecorded, Cell::Text(TextValue::NotRecorded(_)) | Cell::Value(Value::NotRecorded(_))) => true,
            _ => false,
        }
    }
}

impl Keep {
    pub fn new(column: u8, words: impl IntoIterator<Item = Word>) -> Keep {
        Keep { column, words: words.into_iter().collect() }
    }

    fn holds(&self, cells: &[Cell]) -> bool {
        cells.get(usize::from(self.column)).is_some_and(|cell| self.words.iter().any(|word| word.holds(cell)))
    }
}

impl Order {
    pub fn new(column: u8, descending: bool) -> Order {
        Order { column, descending, addend: None, ranks: None, signed: None, vacant: None }
    }

    pub fn plus(mut self, column: u8) -> Order {
        self.addend = Some(column);
        self
    }

    pub fn signed(mut self, negative: u8, positive: u8, slots: impl IntoIterator<Item = i64>) -> Order {
        let mut slots: Vec<i64> = slots.into_iter().collect();
        slots.sort_unstable();
        slots.dedup();
        self.signed = Some(Signed { negative, positive, slots: Arc::from(slots) });
        self
    }

    pub fn vacant(mut self, vacant: Vacant) -> Order {
        self.vacant = Some(vacant);
        self
    }

    pub fn ranked(mut self, ranks: impl IntoIterator<Item = (i64, u32)>) -> Order {
        let mut ranks: Vec<(i64, u32)> = ranks.into_iter().collect();
        ranks.sort_unstable();
        ranks.dedup_by_key(|(slot, _)| *slot);
        self.ranks = Some(Arc::from(ranks));
        self
    }

    fn key(&self, cells: &[Cell]) -> Option<Key> {
        let held = cells.get(usize::from(self.column))?;
        if let Some(other) = self.addend {
            let pair = [held.value(), cells.get(usize::from(other))?.value()];
            if pair.iter().all(Option::is_none) {
                return None;
            }
            return Value::sum(pair.into_iter().flatten()).ok()?.measured().map(Key::Number);
        }
        let zero = Cell::Value(Value::Zero);
        let cell = match (held, self.vacant) {
            (Cell::Value(Value::NotApplicable(_)), Some(Vacant::Zero)) => &zero,
            (Cell::Value(Value::NotApplicable(_)), Some(Vacant::Column(other))) => cells.get(usize::from(other)).unwrap_or(held),
            _ => held,
        };
        match cell {
            Cell::Int(n) => match &self.ranks {
                Some(ranks) => ranks.binary_search_by_key(n, |(slot, _)| *slot).ok().map(|at| Key::Number(Fixed::from(i64::from(ranks[at].1)))),
                None => Some(Key::Number(Fixed::from(*n))),
            },
            Cell::Value(value) => value.measured().map(|n| match &self.signed {
                Some(signed) if signed.negates(cells) => Key::Number(Fixed::ZERO.checked_sub(n).unwrap_or(n)),
                _ => Key::Number(n),
            }),
            cell => written(cell).map(|text| Key::Text(Arc::from(fold(text)))),
        }
    }

    pub fn compare(&self, a: &(u64, Option<Key>), b: &(u64, Option<Key>)) -> Ordering {
        let by_key = match (&a.1, &b.1) {
            (Some(x), Some(y)) if self.descending => y.cmp(x),
            (Some(x), Some(y)) => x.cmp(y),
            (Some(_), None) => Ordering::Less,
            (None, Some(_)) => Ordering::Greater,
            (None, None) => Ordering::Equal,
        };
        by_key.then_with(|| b.0.cmp(&a.0))
    }
}

impl Sift {
    pub fn unranked(&self) -> Sift {
        Sift { order: self.order.as_ref().map(|order| Order { ranks: None, ..order.clone() }), ..self.clone() }
    }

    pub fn is_plain(&self) -> bool {
        self.search.is_none() && self.keep.is_empty() && self.order.is_none()
    }

    pub fn admits(&self, cells: &[Cell]) -> bool {
        self.search.as_ref().is_none_or(|search| search.finds(cells)) && self.keep.iter().all(|keep| keep.holds(cells))
    }

    pub fn key(&self, cells: &[Cell]) -> Option<Key> {
        self.order.as_ref().and_then(|order| order.key(cells))
    }

    pub fn sorted(&self, admitted: &[(u64, Option<Key>)]) -> Option<Vec<u64>> {
        let order = self.order.as_ref()?;
        let mut keyed = admitted.to_vec();
        keyed.sort_by(|a, b| order.compare(a, b));
        Some(keyed.into_iter().map(|(source, _)| source).collect())
    }

    pub fn top(sorted: Option<&[u64]>, admitted: &[(u64, Option<Key>)], offset: u64, limit: u32) -> Vec<(u64, u64)> {
        let total = admitted.len() as u64;
        match sorted {
            Some(sorted) => sorted.iter().enumerate().skip(usize::try_from(offset).unwrap_or(usize::MAX)).take(limit as usize).map(|(rank, &source)| (total - 1 - rank as u64, source)).collect(),
            None => {
                let hi = total.saturating_sub(offset);
                let lo = hi.saturating_sub(u64::from(limit));
                (lo..hi).rev().map(|position| (position, admitted[position as usize].0)).collect()
            }
        }
    }

    pub fn window(&self, admitted: &[(u64, Option<Key>)], offset: u64, limit: u32) -> Vec<(u64, u64)> {
        Sift::top(self.sorted(admitted).as_deref(), admitted, offset, limit)
    }
}
