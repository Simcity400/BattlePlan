use std::marker::PhantomData;

use crate::batch::{Stored, keep_stored};
use crate::{AliveAt, Births, CarriedAt, CarriedView, CellsAt, Changed, ColumnAt, History, HourRows, Key, Lifetimes, LogAt, Moves, Refusal, SampledAt, SpansAt, Standings, TableMaskChanges, Upcoming};

#[doc(hidden)]
pub enum Answer {
    Column(ColumnAt<'static>),
    Alive(AliveAt<'static>),
    Rows(Box<HourRows>),
    Changed(Changed),
    TableChanges(Box<TableMaskChanges>),
    Moves(Moves),
    Next(Vec<(Key, Upcoming)>),
    History(History),
    Born(Births),
    Lifetimes(Lifetimes),
    Log(LogAt),
    Spans(SpansAt),
    Carried(CarriedAt),
    CarriedView(CarriedView),
    Sampled(SampledAt),
    Standings(Standings),
    Cells(CellsAt),
}

mod sealed {
    pub trait Sealed {}
}

pub trait Answered<'r>: Sized + sealed::Sealed {
    #[doc(hidden)]
    fn from_answer(answer: Answer) -> Option<Self>;
}

macro_rules! answered {
    ($($variant:ident => $type:ty),+ $(,)?) => {$(
        impl sealed::Sealed for $type {}
        impl<'r> Answered<'r> for $type {
            fn from_answer(answer: Answer) -> Option<Self> {
                match answer {
                    Answer::$variant(held) => Some(held),
                    _ => None,
                }
            }
        }
    )+};
}

impl sealed::Sealed for ColumnAt<'_> {}

impl<'r> Answered<'r> for ColumnAt<'r> {
    fn from_answer(answer: Answer) -> Option<Self> {
        match answer {
            Answer::Column(held) => Some(held),
            _ => None,
        }
    }
}

impl sealed::Sealed for HourRows {}

impl<'r> Answered<'r> for HourRows {
    fn from_answer(answer: Answer) -> Option<Self> {
        match answer {
            Answer::Rows(held) => Some(*held),
            _ => None,
        }
    }
}

impl sealed::Sealed for TableMaskChanges {}

impl<'r> Answered<'r> for TableMaskChanges {
    fn from_answer(answer: Answer) -> Option<Self> {
        match answer {
            Answer::TableChanges(held) => Some(*held),
            _ => None,
        }
    }
}

impl sealed::Sealed for AliveAt<'_> {}

impl<'r> Answered<'r> for AliveAt<'r> {
    fn from_answer(answer: Answer) -> Option<Self> {
        match answer {
            Answer::Alive(held) => Some(held),
            _ => None,
        }
    }
}

answered! {
    Changed => Changed,
    Moves => Moves,
    Next => Vec<(Key, Upcoming)>,
    History => History,
    Born => Births,
    Lifetimes => Lifetimes,
    Log => LogAt,
    Spans => SpansAt,
    Carried => CarriedAt,
    CarriedView => CarriedView,
    Sampled => SampledAt,
    Standings => Standings,
    Cells => CellsAt,
}

pub struct Answers<'r> {
    answers: Stored,
    _reader: PhantomData<&'r ()>,
}

impl<'r> Answers<'r> {
    pub(crate) fn new(answers: Stored) -> Self {
        Self { answers, _reader: PhantomData }
    }

    pub fn take<T: Answered<'r>>(&mut self, slot: crate::Slot<T>) -> Result<T, Refusal> {
        match self.answers.get_mut(slot.index()).and_then(Option::take) {
            Some(Ok(answer)) => T::from_answer(answer).ok_or_else(|| Refusal::refused("another batch's slot", "this slot was made by another batch")),
            Some(Err(refusal)) => Err(refusal),
            None => Err(Refusal::refused("already taken", "this answer was taken before")),
        }
    }

    pub fn len(&self) -> usize {
        self.answers.len()
    }

    pub fn is_empty(&self) -> bool {
        self.answers.is_empty()
    }
}

impl Drop for Answers<'_> {
    fn drop(&mut self) {
        keep_stored(std::mem::take(&mut self.answers));
    }
}
