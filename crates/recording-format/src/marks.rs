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
    FormDecl { name: name.to_owned(), kind: FormKind::Log, carry: Carry::None, seed: Seed::Run, carry_table: true }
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

#[cfg(test)]
mod tests {
    use super::{Refresh, read_at, read_owner, scheduled};

    #[test]
    fn a_table_is_read_by_its_rule_unless_an_exception_says_otherwise() {
        for hour in -60..200 {
            assert!(scheduled(Refresh::Hourly, hour) && scheduled(Refresh::Sliced, hour) && !scheduled(Refresh::Static, hour));
            assert_eq!(scheduled(Refresh::Daily { slot: 5 }, hour), hour.rem_euclid(24) == 5, "hour {hour}");
            assert_eq!(scheduled(Refresh::Daily { slot: 29 }, hour), hour.rem_euclid(24) == 5, "a slot past the period wraps, hour {hour}");
            assert!(!read_at(Refresh::Hourly, hour, Some(false)) && read_at(Refresh::Static, hour, Some(true)));
            for owner in 0..50 {
                let slot = owner % 24 == hour.rem_euclid(24) as u32;
                assert!(read_owner(Refresh::Sliced, hour, true, None, Some(hour - 3), owner), "a whole read reads every owner");
                assert!(read_owner(Refresh::Sliced, hour, false, None, Some(hour), owner));
                assert!(!read_owner(Refresh::Sliced, hour, false, None, Some(hour - 1), owner));
                assert_eq!(read_owner(Refresh::Sliced, hour, false, None, None, owner), slot, "with no read hour, the owner's slot");
                assert!(!read_owner(Refresh::Sliced, hour, false, Some(false), Some(hour), owner), "a table not read at all reads no owner");
            }
        }
    }
}
