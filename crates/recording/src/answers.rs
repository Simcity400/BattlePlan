use crate::{AliveAt, Births, Buckets, CarriedAt, Changed, ColumnAt, History, HourRows, Key, LogAt, Refusal, SpansAt, Upcoming};

#[doc(hidden)]
pub enum Answer<'r> {
    Column(ColumnAt<'r>),
    Alive(AliveAt<'r>),
    Rows(Box<HourRows>),
    Changed(Changed),
    Next(Vec<(Key, Upcoming)>),
    History(History),
    Born(Births),
    Log(LogAt),
    Spans(SpansAt),
    Carried(CarriedAt),
    Window(Buckets),
}

mod sealed {
    pub trait Sealed {}
}

pub trait Answered<'r>: Sized + sealed::Sealed {
    #[doc(hidden)]
    fn from_answer(answer: Answer<'r>) -> Option<Self>;
}

macro_rules! answered {
    ($($variant:ident => $type:ty),+ $(,)?) => {$(
        impl sealed::Sealed for $type {}
        impl<'r> Answered<'r> for $type {
            fn from_answer(answer: Answer<'r>) -> Option<Self> {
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
    fn from_answer(answer: Answer<'r>) -> Option<Self> {
        match answer {
            Answer::Column(held) => Some(held),
            _ => None,
        }
    }
}

impl sealed::Sealed for HourRows {}

impl<'r> Answered<'r> for HourRows {
    fn from_answer(answer: Answer<'r>) -> Option<Self> {
        match answer {
            Answer::Rows(held) => Some(*held),
            _ => None,
        }
    }
}

impl sealed::Sealed for AliveAt<'_> {}

impl<'r> Answered<'r> for AliveAt<'r> {
    fn from_answer(answer: Answer<'r>) -> Option<Self> {
        match answer {
            Answer::Alive(held) => Some(held),
            _ => None,
        }
    }
}

answered! {
    Changed => Changed,
    Next => Vec<(Key, Upcoming)>,
    History => History,
    Born => Births,
    Log => LogAt,
    Spans => SpansAt,
    Carried => CarriedAt,
    Window => Buckets,
}

pub struct Answers<'r> {
    answers: Vec<Option<Result<Answer<'r>, Refusal>>>,
}

impl<'r> Answers<'r> {
    pub(crate) fn new(answers: Vec<Result<Answer<'r>, Refusal>>) -> Self {
        Self { answers: answers.into_iter().map(Some).collect() }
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
