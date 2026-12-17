use crate::{Memory, cpdx_array::Array};

pub enum Buffer<'a, T> {
    Count,
    Exact(&'a mut [T]),
    Growing(&'a mut Vec<T>),
    GrowingFrom(&'a mut Vec<T>, usize),
}

impl<T: Default> Buffer<'_, T> {
    pub fn ensure(&mut self, required: usize) -> Result<bool, &'static str> {
        if required <= self.len() {
            return Ok(true);
        }
        let (values, start) = match self {
            Self::Count | Self::Exact(_) => return Ok(false),
            Self::Growing(values) => (values, 0),
            Self::GrowingFrom(values, start) => (values, *start),
        };
        let end = start
            .checked_add(required)
            .ok_or("capture buffer length overflow")?;
        grow(values, end)?;
        Ok(true)
    }
}

pub fn grow<T: Default>(values: &mut Vec<T>, end: usize) -> Result<(), &'static str> {
    if end <= values.len() {
        return Ok(());
    }
    let len = values.len().saturating_mul(2).max(end);
    engine_allocation::resize_default(values, len).map_err(|_| "capture buffer allocation failed")
}

impl<T> Buffer<'_, T> {
    pub fn is_growing(&self) -> bool {
        !matches!(self, Self::Count | Self::Exact(_))
    }

    pub fn suffix(&mut self, start: usize) -> Buffer<'_, T> {
        match self {
            Self::Count => Buffer::Count,
            Self::Exact(values) => Buffer::Exact(&mut values[start..]),
            Self::Growing(values) => Buffer::GrowingFrom(values, start),
            Self::GrowingFrom(values, offset) => Buffer::GrowingFrom(values, *offset + start),
        }
    }
}

impl<T> std::ops::Deref for Buffer<'_, T> {
    type Target = [T];
    fn deref(&self) -> &[T] {
        match self {
            Self::Count => &[],
            Self::Exact(values) => values,
            Self::Growing(values) => values,
            Self::GrowingFrom(values, start) => &values[*start..],
        }
    }
}

impl<T> std::ops::DerefMut for Buffer<'_, T> {
    fn deref_mut(&mut self) -> &mut [T] {
        match self {
            Self::Count => &mut [],
            Self::Exact(values) => values,
            Self::Growing(values) => values,
            Self::GrowingFrom(values, start) => &mut values[*start..],
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Rows {
        len: usize,
    },
    Truncated {
        len: usize,
        unread_rows: u32,
    },
    Unavailable {
        reason: &'static str,
    },
}

impl Outcome {
    pub fn len(self) -> usize {
        match self {
            Self::Rows { len } | Self::Truncated { len, .. } => len,
            Self::Unavailable { .. } => 0,
        }
    }

    pub fn is_empty(self) -> bool {
        self.len() == 0
    }
}

pub fn pointers<R: Default>(
    memory: &impl Memory,
    array: Array,
    mut output: Buffer<'_, R>,
    mut read_row: impl FnMut(u32, usize) -> Result<R, &'static str>,
) -> Outcome {
    if array.count == 0 {
        return Outcome::Unavailable {
            reason: "table has no sentinel slot",
        };
    }
    if let Err(reason) = output.ensure(array.count.saturating_sub(1) as usize) {
        return Outcome::Unavailable { reason };
    }
    let mut len = 0;
    let mut unread_rows = 0;
    let source = match array.slice(1, array.count - 1, 8) {
        Ok(source) => source,
        Err(_) => {
            return Outcome::Unavailable {
                reason: "table address overflow",
            };
        }
    };
    let result = crate::cpdx_array::pointers(
        memory,
        source,
        "table pointer unreadable",
        |index, pointer| {
            if pointer == 0 {
                return Ok(());
            }
            if len == output.len() {
                unread_rows += 1;
                return Ok(());
            }
            output[len] = read_row(index + 1, pointer)?;
            len += 1;
            Ok(())
        },
    );
    if let Err(reason) = result {
        return Outcome::Unavailable { reason };
    }
    if unread_rows == 0 {
        Outcome::Rows { len }
    } else {
        Outcome::Truncated { len, unread_rows }
    }
}
