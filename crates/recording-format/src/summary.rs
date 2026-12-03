use crate::cell::State;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Values {
    pub first: i64,
    pub last: i64,
    pub min: i64,
    pub max: i64,
    pub sum: i128,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Summary {
    pub recorded: u32,
    pub missing: u32,
    pub unrecorded: u32,
    pub absent: u32,
    pub values: Option<Values>,
}

impl Summary {
    pub fn hours(&self) -> u32 {
        self.recorded + self.missing + self.unrecorded + self.absent
    }

    pub fn add(&mut self, state: State, value: i64, hours: u32) {
        if hours == 0 {
            return;
        }
        match state {
            State::Value => {
                self.recorded += hours;
                let total = i128::from(value) * i128::from(hours);
                self.values = Some(match self.values {
                    None => Values { first: value, last: value, min: value, max: value, sum: total },
                    Some(held) => Values { first: held.first, last: value, min: held.min.min(value), max: held.max.max(value), sum: held.sum + total },
                });
            }
            State::Missing => self.missing += hours,
            State::Unrecorded => self.unrecorded += hours,
            State::Absent => self.absent += hours,
        }
    }

    pub fn merge(&mut self, later: &Summary) {
        self.recorded += later.recorded;
        self.missing += later.missing;
        self.unrecorded += later.unrecorded;
        self.absent += later.absent;
        self.values = match (self.values, later.values) {
            (None, values) | (values, None) => values,
            (Some(early), Some(late)) => Some(Values {
                first: early.first,
                last: late.last,
                min: early.min.min(late.min),
                max: early.max.max(late.max),
                sum: early.sum + late.sum,
            }),
        };
    }
}
