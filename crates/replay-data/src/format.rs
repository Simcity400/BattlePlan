use crate::{FORMAT_VERSION, codec::invalid, rows::TableId};
use std::io;

pub const GAME_SCORE_DISABLED_REASON: &str = "game score capture disabled at attachment";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(any(test, feature = "test-support"), derive(replay_spool::Spooled))]
pub struct FormatVersion(u16);

impl Default for FormatVersion {
    fn default() -> Self {
        Self::CURRENT
    }
}

impl FormatVersion {
    pub const CURRENT: Self = Self(FORMAT_VERSION);

    pub fn read(version: u16) -> io::Result<Self> {
        if version != FORMAT_VERSION {
            return Err(invalid(format!("row format {version}; this build reads row format {FORMAT_VERSION} only")));
        }
        Ok(Self(version))
    }

    pub const fn version(self) -> u16 {
        self.0
    }

    pub fn table_refusal(self, table: TableId) -> Option<String> {
        table.retired_refusal()
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn fields(self, table: TableId) -> usize {
        table.field_count()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_current_row_format_reads() {
        assert_eq!(FormatVersion::read(FORMAT_VERSION).unwrap(), FormatVersion::CURRENT);
        for version in [0, FORMAT_VERSION + 1, 156] {
            assert_eq!(FormatVersion::read(version).unwrap_err().kind(), io::ErrorKind::InvalidData);
        }
    }
}
