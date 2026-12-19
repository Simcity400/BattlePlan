use super::*;

pub const EQUIPMENT_DESTRUCTION_PARTIAL_REASON: &str =
    "equipment destruction first/branch interval is partial";

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum EquipmentDestructionCoverage {
    #[default]
    Complete = 0,
    SupplementalUnavailable = 1,
    PartialInterval = 2,
}

impl EquipmentDestructionRow {
    pub fn removal(
        country: u32,
        cause: EquipmentDestructionCause,
        variant: u64,
        amount_raw: i64,
    ) -> Self {
        Self {
            country,
            cause,
            variant,
            amount_raw,
            coverage: Recorded::Value(EquipmentDestructionCoverage::Complete),
            unavailable_reason: Recorded::Value(String::new()),
        }
    }

    pub fn aggregate(mut rows: Vec<Self>) -> Result<Vec<Self>, &'static str> {
        rows.sort_unstable_by_key(Self::key);
        let mut write = 0usize;
        for read in 0..rows.len() {
            if rows[read].amount_raw == 0 {
                return Err("equipment destruction zero event");
            }
            if write > 0 && rows[write - 1].key() == rows[read].key() {
                rows[write - 1].amount_raw = rows[write - 1]
                    .amount_raw
                    .checked_add(rows[read].amount_raw)
                    .ok_or("equipment destruction hourly total overflow")?;
            } else {
                rows.swap(write, read);
                write += 1;
            }
        }
        rows.truncate(write);
        rows.retain(|row| row.amount_raw != 0);
        Ok(rows)
    }

    pub fn mark_incomplete(
        rows: &mut Vec<Self>,
        coverage: EquipmentDestructionCoverage,
        reason: &str,
    ) -> Result<(), &'static str> {
        let reason = allocation::string(reason).map_err(|_| "collector allocation failed")?;
        allocation::reserve_exact(rows, 1).map_err(|_| "collector allocation failed")?;
        rows.insert(
            0,
            Self {
                coverage: Recorded::Value(coverage),
                unavailable_reason: Recorded::Value(reason),
                ..Self::default()
            },
        );
        Ok(())
    }
}

impl NativeValue for EquipmentDestructionCoverage {
    fn heap_bytes(&self) -> usize {
        0
    }
    fn try_clone(&self) -> io::Result<Self> {
        Ok(*self)
    }

    fn field(&self) -> Field<'_> {
        Field::U8(*self as u8)
    }

    fn from_field(field: Field<'_>) -> io::Result<Self> {
        match field {
            Field::U8(0) => Ok(Self::Complete),
            Field::U8(1) => Ok(Self::SupplementalUnavailable),
            Field::U8(2) => Ok(Self::PartialInterval),
            _ => Err(invalid("unsupported equipment destruction coverage")),
        }
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum DivisionDeletionDisposition {
    #[default]
    Loss = 0,
    Returned = 1,
    Merged = 2,
    HqTransferred = 3,
    VolunteerTransferred = 4,
    ExileTransferred = 5,
}

impl DivisionDeletionDisposition {
    pub const fn is_temporary_transfer(self) -> bool {
        matches!(self, Self::VolunteerTransferred | Self::ExileTransferred)
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Loss => "loss",
            Self::Returned => "returned",
            Self::Merged => "merged",
            Self::HqTransferred => "hq_transferred",
            Self::VolunteerTransferred => "volunteer_transferred",
            Self::ExileTransferred => "exile_transferred",
        }
    }
}

impl NativeValue for DivisionDeletionDisposition {
    fn heap_bytes(&self) -> usize {
        0
    }
    fn try_clone(&self) -> io::Result<Self> {
        Ok(*self)
    }

    fn field(&self) -> Field<'_> {
        Field::U8(*self as u8)
    }

    fn from_field(field: Field<'_>) -> io::Result<Self> {
        match field {
            Field::U8(0) => Ok(Self::Loss),
            Field::U8(1) => Ok(Self::Returned),
            Field::U8(2) => Ok(Self::Merged),
            Field::U8(3) => Ok(Self::HqTransferred),
            Field::U8(4) => Ok(Self::VolunteerTransferred),
            Field::U8(5) => Ok(Self::ExileTransferred),
            Field::U8(_) => Err(invalid("unsupported division deletion disposition")),
            _ => Err(invalid("field type differs from schema")),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DivisionEquipmentDeletionRow {
    pub division_handle: u64,
    pub country: u32,
    pub expeditionary_owner: u32,
    pub disposition: DivisionDeletionDisposition,
    pub cause: Option<EquipmentDestructionCause>,
}

impl Default for DivisionEquipmentDeletionRow {
    fn default() -> Self {
        Self {
            division_handle: 0,
            country: 0,
            expeditionary_owner: 0,
            disposition: DivisionDeletionDisposition::Loss,
            cause: Some(EquipmentDestructionCause::Unknown),
        }
    }
}

impl DivisionEquipmentDeletionRow {
    pub fn aggregate(mut rows: Vec<(usize, Self)>) -> Result<Vec<Self>, &'static str> {
        rows.sort_unstable_by_key(|(index, row)| (row.division_handle, *index));
        let mut write = 0;
        for read in 0..rows.len() {
            if write > 0 && rows[write - 1].1.division_handle == rows[read].1.division_handle {
                if !rows[write - 1].1.disposition.is_temporary_transfer() {
                    return Err("equipment deletion division recorded twice in one hour");
                }
                rows.swap(write - 1, read);
            } else {
                rows.swap(write, read);
                write += 1;
            }
        }
        rows.truncate(write);
        allocation::collect_vec(rows.into_iter().map(|(_, row)| row))
            .map_err(|_| "collector allocation failed")
    }

    pub const fn valid_disposition(&self) -> bool {
        match (self.disposition, self.cause) {
            (DivisionDeletionDisposition::Loss, Some(cause)) => cause.is_division_deletion(),
            (DivisionDeletionDisposition::Loss, None) => false,
            (_, None) => true,
            (_, Some(_)) => false,
        }
    }

    pub const fn event_name(&self) -> &'static str {
        match self.cause {
            Some(cause) => cause.as_str(),
            None => self.disposition.as_str(),
        }
    }
}
typed_codec!(DivisionEquipmentDeletionRow, 64,
|row| row.division_handle as u128,
|key| Self { division_handle: key as u64, ..Default::default() },
{ 0 => (country): U32, 1 => (expeditionary_owner): U32, 2 => (disposition): U8, 3 => (cause): U8 }, |row| {
    if row.division_handle >> 32 == 0 {
        Err(invalid("deleted division handle has a null id"))
    } else if !row.valid_disposition() {
        Err(invalid("invalid division deletion disposition"))
    } else {
        Ok(())
    }
});

crate::native!(EquipmentDestructionCoverage);

crate::native!(DivisionDeletionDisposition);
