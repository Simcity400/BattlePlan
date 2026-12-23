use replay_data::rows::TableSchema;
use replay_frame::frame::{OperandStatus, Tables};
use std::io;

pub struct Read<'a, R> {
    rows: &'a [R],
    complete: bool,
}

impl<'a, R> Read<'a, R> {
    pub fn rows(&self) -> &'a [R] {
        self.rows
    }

    pub fn is_complete(&self) -> bool {
        self.complete
    }
}

fn decoded<T: TableSchema, F: Tables + ?Sized>(frame: &F, fields: u64) -> &[T::Row] {
    match frame.rows::<T>(fields) {
        Some(rows) => rows.as_slice(),
        None => &[],
    }
}

pub fn available<T: TableSchema, F: Tables + ?Sized>(frame: &F) -> io::Result<Read<'_, T::Row>> {
    available_fields::<T, F>(frame, u64::MAX)
}

pub(crate) fn available_fields<T: TableSchema, F: Tables + ?Sized>(frame: &F, fields: u64) -> io::Result<Read<'_, T::Row>> {
    match frame.table_status(T::ID) {
        OperandStatus::Complete => Ok(Read { rows: decoded::<T, F>(frame, fields), complete: true }),
        OperandStatus::Truncated(_) => Ok(Read { rows: decoded::<T, F>(frame, fields), complete: false }),
        OperandStatus::Unavailable(_) | OperandStatus::NotRecorded(_) => Ok(Read { rows: &[], complete: false }),
        OperandStatus::WrongLayout | OperandStatus::TruncatedWrongLayout(_) => Err(io::Error::new(io::ErrorKind::InvalidData, format!("hour {} {:?} contains another table's rows", frame.at_hour(), T::ID))),
    }
}

pub fn whole<T: TableSchema, F: Tables + ?Sized>(frame: &F) -> Option<&[T::Row]> {
    match available::<T, F>(frame) {
        Ok(read) if read.is_complete() => Some(read.rows()),
        _ => None,
    }
}
