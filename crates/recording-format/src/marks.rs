use crate::cell::ColumnKind;
use crate::directory::{Refresh, TableSpec};
use crate::forms::{Carry, FormDecl, FormKind, Seed};
use crate::ids::{FormId, Hour, Key, TableId};

pub const READS: &str = "recorder.reads";

pub const TIMINGS: &str = "recorder.timings";

pub const READ: u16 = 0;

pub const WHOLE: u16 = 1;

pub const FLAGS: u16 = 0;

pub const CALLBACK_NS: u16 = 1;

pub const POOL_BYTES: u16 = 2;

pub const DROPPED_FRAMES: u16 = 3;

pub fn hidden_log(name: &str) -> FormDecl {
    FormDecl::fact(name.to_owned(), FormKind::Log, Carry::None, Seed::Run, true)
}

pub fn reads_spec(form: FormId) -> TableSpec {
    TableSpec::log(TableId::Carry(form), &[ColumnKind::Number; 2])
}

pub fn timings_spec(form: FormId) -> TableSpec {
    TableSpec::log(TableId::Carry(form), &[ColumnKind::Number; 4])
}

pub fn reads_key(table: TableId) -> Option<Key> {
    match table {
        TableId::Recorded(id) => Some(Key::from(id)),
        TableId::Form(_) | TableId::Carry(_) => None,
    }
}

pub fn scheduled(refresh: Refresh, hour: Hour) -> bool {
    match refresh {
        Refresh::Hourly | Refresh::Sliced => true,
        Refresh::Static => false,
        Refresh::Daily { slot } => {
            let period = replay_data::cadence::STAGGER_PERIOD;
            hour.rem_euclid(period) == (slot % period as u32) as Hour
        }
    }
}

pub fn read_at(refresh: Refresh, hour: Hour, exception: Option<bool>) -> bool {
    exception.unwrap_or_else(|| scheduled(refresh, hour))
}

pub fn read_owner(refresh: Refresh, hour: Hour, whole: bool, exception: Option<bool>, sampled: Option<Hour>, owner: u32) -> bool {
    if whole {
        return true;
    }
    if exception == Some(false) {
        return false;
    }
    match refresh {
        Refresh::Sliced => match sampled {
            Some(at) => at == hour,
            None => owner % replay_data::cadence::STAGGER_PERIOD as u32 == hour.rem_euclid(replay_data::cadence::STAGGER_PERIOD) as u32,
        },
        other => read_at(other, hour, exception),
    }
}
