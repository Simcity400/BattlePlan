use replay_data::rows::{CountryLinkRow, TableId};
use std::{collections::HashMap, io};

pub fn identity_build_warnings(identity: &replay_data::identity::Identity) -> Vec<String> {
    use engine_executable::{build, executable_tables};
    let installed = executable_tables::is_initialized().then(executable_tables::get);
    let recorded = build::RecordedBuild {
        version: &identity.game_version,
        identity: build::ExecutableIdentity {
            size: identity.exe_size,
            sha256: identity.exe_hash,
        },
    };
    let Some(tables) = installed else {
        return Vec::new();
    };
    recorded
        .warning((tables.identity(), tables.version.as_deref().ok()))
        .into_iter()
        .chain(tables.warnings())
        .collect()
}

pub fn link_slot(links: &[CountryLinkRow], raw: u32) -> Option<u32> {
    link_slot_in(&replay_frame::frame::Rowset::Decoded(links), raw)
}

pub fn link_slot_in(
    links: &replay_frame::frame::Rowset<'_, CountryLinkRow>,
    raw: u32,
) -> Option<u32> {
    let slot = links
        .get(u128::from(raw))
        .ok()
        .flatten()
        .map(|link| link.canonical_slot);
    if slot.is_none() && raw != 0 {
        crate::triggers::Failure::input(
            TableId::CountryLinks,
            "canonical_slot",
            None,
            format!("raw country {raw} has no country links row"),
        )
        .resolution_failed();
    }
    slot
}

pub fn link_slots(links: &[CountryLinkRow]) -> HashMap<u32, u32> {
    link_slots_of(links.iter().map(|link| (link.id, link.canonical_slot)))
}

pub fn link_slots_of(links: impl IntoIterator<Item = (u32, u32)>) -> HashMap<u32, u32> {
    let mut slots = HashMap::new();
    let mut ambiguous = std::collections::HashSet::new();
    for (id, canonical_slot) in links {
        if slots
            .insert(id, canonical_slot)
            .is_some_and(|slot| slot != canonical_slot)
        {
            ambiguous.insert(id);
        }
    }
    for raw in ambiguous {
        slots.remove(&raw);
    }
    slots
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RecordedRows<'a, R> {
    Complete(R),
    Truncated { rows: R, missing: u32 },
    Unavailable { reason: &'a str },
    NotRecorded { mode: replay_data::scope::CaptureMode },
}

impl<R> RecordedRows<'_, R> {
    pub fn missing_reason(&self, table: TableId, hour: i32) -> Option<String> {
        let what = table.words();
        match self {
            Self::Complete(_) => None,
            Self::Truncated { missing, .. } => {
                Some(format!("{what}: read only in part ({missing} rows not read)"))
            }
            Self::Unavailable { reason } => Some(unavailable_reason(&what, reason)),
            Self::NotRecorded { mode } => Some(not_recorded(hour, table, mode)),
        }
    }

    pub fn into_rows(self, table: TableId, hour: i32) -> Result<(R, Option<String>), String> {
        let what = table.words();
        match self {
            Self::Complete(rows) => Ok((rows, None)),
            Self::Truncated { rows, missing } => Ok((
                rows,
                Some(format!("{what}: read only in part ({missing} rows not read)")),
            )),
            Self::Unavailable { reason } => Err(unavailable_reason(&what, reason)),
            Self::NotRecorded { mode } => Err(not_recorded(hour, table, mode)),
        }
    }
}

fn unavailable_reason(what: &str, reason: &str) -> String {
    if reason.is_empty() {
        format!("{what}: not available")
    } else {
        format!("{what}: not available ({reason})")
    }
}

pub fn not_recorded(hour: i32, table: TableId, mode: impl std::fmt::Display) -> String {
    format!("{} is not recorded at hour {hour} in a {mode} recording", table.words())
}

pub fn recorded_rows_in<'a, T: replay_data::rows::TableSchema>(
    frame: replay_frame::frame::HourFrame<'a>,
    mask: u64,
) -> io::Result<RecordedRows<'a, replay_frame::frame::Rowset<'a, T::Row>>> {
    use replay_frame::frame::OperandStatus;
    match frame.status(T::ID) {
        OperandStatus::WrongLayout | OperandStatus::TruncatedWrongLayout(_) => {
            Err(crate::invalid(format!("{} holds rows of another kind", T::ID.words())))
        }
        OperandStatus::Complete => Ok(RecordedRows::Complete(frame.held::<T>(mask))),
        OperandStatus::Truncated(missing) => Ok(RecordedRows::Truncated {
            rows: frame.held::<T>(mask),
            missing,
        }),
        OperandStatus::Unavailable(reason) => Ok(RecordedRows::Unavailable { reason }),
        OperandStatus::NotRecorded(mode) => Ok(RecordedRows::NotRecorded { mode }),
    }
}

#[cfg(test)]
mod tests;
