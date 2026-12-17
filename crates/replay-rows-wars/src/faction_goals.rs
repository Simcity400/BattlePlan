use super::*;

#[derive(Debug, Default, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "test-support", derive(replay_spool::Spooled))]
pub struct FactionGoalStatusRow {
    pub faction: u64,
    pub manifest: Option<u32>,
}
typed_codec!(FactionGoalStatusRow, 64, |row| row.faction as u128,
    |key| Self { faction: key as u64, ..Default::default() },
    { 0 => (manifest): OptionalU32 }, |_row| Ok(()));

#[derive(Debug, Default, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "test-support", derive(replay_spool::Spooled))]
pub struct FactionGoalEntryRow {
    pub faction: u64,
    pub kind: u8,
    pub ordinal: u32,
    pub token: Option<u32>,
    pub status: i32,
    pub progress_raw: i64,
    pub active_sections: Vec<u32>,
    pub date: i32,
    pub slots: i32,
}
typed_codec!(FactionGoalEntryRow, 104,
|row| (row.faction as u128) << 40 | (row.kind as u128) << 32 | row.ordinal as u128,
|key| Self { faction: (key >> 40) as u64, kind: (key >> 32) as u8, ordinal: key as u32, ..Default::default() },
{ 0 => (token): OptionalU32, 1 => (status): I32, 2 => (progress_raw): I64, 3 => (date): I32, 4 => (slots): I32, 5 => (active_sections): U32List },
|row| {
    if row.kind > 4 { return Err(invalid("unknown faction goal list kind")); }
    if row.kind == 0 && row.token.is_none() { return Err(invalid("runtime faction goal has no definition")); }
    Ok(())
});
