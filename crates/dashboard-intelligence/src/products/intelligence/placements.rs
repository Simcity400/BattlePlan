use super::Content;
use replay_data::rows::{OperativeMembershipRow, Recorded};
use serde::Serialize;
#[cfg(any(test, feature = "export-types"))]
use ts_rs::TS;

pub use game_model::operatives::{ACTIVE_ROSTER as ACTIVE, CAPTURED, MISSION, OPERATION};

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(any(test, feature = "export-types"), derive(TS))]
#[serde(rename_all = "camelCase")]
pub struct Operative {
    #[doc = " The full handle, as a decimal string."]
    pub id: String,
    pub name: Option<String>,
    #[doc = " Why the name is not shown, when it is not."]
    pub name_missing: Option<String>,
}

impl Operative {
    pub fn of(row: &OperativeMembershipRow, content: &Content) -> Self {
        let (name, name_missing) = match &row.name {
            Recorded::NotRecorded => (None, Some("The operative's name is not recorded".to_owned())),
            Recorded::Value(bytes) => match content.text(content_reader_parser::parser::c_string(bytes)) {
                Some(name) => (Some(name), None),
                None => (None, Some("The operative has no saved name".to_owned())),
            },
        };
        Self { id: row.id.to_string(), name, name_missing }
    }
}

pub fn working(row: &OperativeMembershipRow) -> bool {
    let operation = match row.operation {
        Recorded::Value(operation) => operation,
        Recorded::NotRecorded => None,
    };
    game_model::operatives::working(row.roster_kind, row.assignment, row.action_variant, operation)
}

pub fn target(row: &OperativeMembershipRow) -> Option<u32> {
    let Recorded::Value(Some(target)) = row.target_country else { return None };
    working(row).then_some(target)
}
