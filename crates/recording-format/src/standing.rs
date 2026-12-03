use crate::bits::{Bytes, Out};
use crate::ids::{Hour, ReasonId, StringId};
use crate::refused::Refused;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Standing {
    Complete,
    Truncated { missing: u32 },
    Unavailable(ReasonId),
    NotRecorded(ReasonId),
    Withheld(ReasonId),
}

impl Standing {
    pub(crate) fn write(self, out: &mut Out) {
        match self {
            Standing::Complete => out.u8(0),
            Standing::Truncated { missing } => {
                out.u8(1);
                out.varint(u64::from(missing));
            }
            Standing::Unavailable(reason) => {
                out.u8(2);
                out.varint(u64::from(reason.0));
            }
            Standing::NotRecorded(reason) => {
                out.u8(3);
                out.varint(u64::from(reason.0));
            }
            Standing::Withheld(reason) => {
                out.u8(4);
                out.varint(u64::from(reason.0));
            }
        }
    }

    pub(crate) fn read(bytes: &mut Bytes<'_>) -> Result<Standing, Refused> {
        Ok(match bytes.u8()? {
            0 => Standing::Complete,
            1 => Standing::Truncated { missing: bytes.varint_u32()? },
            2 => Standing::Unavailable(StringId(bytes.varint_u32()?)),
            3 => Standing::NotRecorded(StringId(bytes.varint_u32()?)),
            4 => Standing::Withheld(StringId(bytes.varint_u32()?)),
            _ => return Err(Refused::damaged("a table standing", "names an unknown standing")),
        })
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Standings {
    runs: Vec<(Hour, Standing)>,
}

impl Standings {
    pub fn push(&mut self, hour: Hour, standing: Standing) -> bool {
        if let Some(&(last, held)) = self.runs.last() {
            assert!(hour >= last, "standings arrive in hour order: {hour} after {last}");
            if held == standing {
                return false;
            }
            if last == hour {
                self.runs.pop();
                if self.runs.last().is_some_and(|&(_, before)| before == standing) {
                    return true;
                }
            }
        }
        self.runs.push((hour, standing));
        true
    }

    pub fn at(&self, hour: Hour) -> Option<Standing> {
        let after = self.runs.partition_point(|&(from, _)| from <= hour);
        after.checked_sub(1).map(|at| self.runs[at].1)
    }

    pub fn changes_in(&self, after: Hour, through: Hour) -> bool {
        let from = self.runs.partition_point(|&(from, _)| from <= after);
        self.runs.get(from).is_some_and(|&(hour, _)| hour <= through)
    }

    pub fn runs(&self) -> &[(Hour, Standing)] {
        &self.runs
    }

    pub fn extend(&mut self, more: &[(Hour, Standing)]) {
        for &(hour, standing) in more {
            self.push(hour, standing);
        }
    }

    pub(crate) fn write(&self, out: &mut Out) {
        out.varint(self.runs.len() as u64);
        let mut last = 0;
        for &(hour, standing) in &self.runs {
            out.zigzag(i64::from(hour) - last);
            last = i64::from(hour);
            standing.write(out);
        }
    }

    pub(crate) fn read(bytes: &mut Bytes<'_>) -> Result<Standings, Refused> {
        let count = bytes.count()?;
        let mut runs = Vec::with_capacity(count);
        let mut last = 0i64;
        for _ in 0..count {
            last += bytes.zigzag()?;
            let hour = Hour::try_from(last).map_err(|_| Refused::damaged("a table standing", "names an hour out of range"))?;
            runs.push((hour, Standing::read(bytes)?));
        }
        Ok(Standings { runs })
    }
}
