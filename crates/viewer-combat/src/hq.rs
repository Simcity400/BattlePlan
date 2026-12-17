
use replay_data::{rows::LandCombatSideDetails, rows::tables};
use replay_frame::frame::DecodedFrame;
use std::{fmt, io};
use dashboard_text::table_access::{Available, rows};

const FORMATIONS_FEATURE: u32 = 1 << 17;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Unavailable {
    FeaturesFailed(String),
    FeaturesTruncated,
    FeatureRows(usize),
    FormationsFailed { formation: u64, reason: String },
    FormationNotReached { formation: u64, missing: u32 },
    FormationAbsent { formation: u64 },
}

impl fmt::Display for Unavailable {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::FeaturesFailed(reason) => {
                write!(f, "the SimulationFeatures table is unavailable ({reason})")
            }
            Self::FeaturesTruncated => f.write_str("the SimulationFeatures table is truncated"),
            Self::FeatureRows(count) => write!(
                f,
                "the SimulationFeatures table holds {count} rows instead of one"
            ),
            Self::FormationsFailed { formation, reason } => write!(
                f,
                "the OrdersGroups table holding the commander's formation {formation} is unavailable ({reason})"
            ),
            Self::FormationNotReached { formation, missing } => write!(
                f,
                "the truncated OrdersGroups table ({missing} rows not reached) lacks the commander's formation {formation}"
            ),
            Self::FormationAbsent { formation } => write!(
                f,
                "the OrdersGroups table has no row for the commander's formation {formation}"
            ),
        }
    }
}

pub(super) fn unit(
    frame: &DecodedFrame,
    side: &LandCombatSideDetails,
) -> io::Result<Result<u64, Unavailable>> {
    if side.commander == 0 || side.commander_category as u32 >= 2 {
        return Ok(Ok(0));
    }
    let flags = match rows::<tables::SimulationFeatures>(frame)? {
        Available::Complete([flags]) => flags,
        Available::Complete(rows) => return Ok(Err(Unavailable::FeatureRows(rows.len()))),
        Available::Truncated { .. } => return Ok(Err(Unavailable::FeaturesTruncated)),
        Available::Unavailable { reason } => {
            return Ok(Err(Unavailable::FeaturesFailed(reason.to_owned())));
        }
        Available::NotRecorded { mode } => {
            return Ok(Err(Unavailable::FeaturesFailed(format!(
                "not recorded in a {mode} recording"
            ))));
        }
    };
    let formation = side.commander_formation;
    if flags.dlc_mask & FORMATIONS_FEATURE == 0 || formation == 0 {
        return Ok(Ok(0));
    }
    let groups = rows::<tables::OrdersGroups>(frame)?;
    let Some(row) = groups.rows().iter().find(|row| row.handle == formation) else {
        return Ok(Err(match groups {
            Available::Complete(_) => Unavailable::FormationAbsent { formation },
            Available::Truncated { missing, .. } => {
                Unavailable::FormationNotReached { formation, missing }
            }
            Available::Unavailable { reason } => Unavailable::FormationsFailed {
                formation,
                reason: reason.to_owned(),
            },
            Available::NotRecorded { mode } => Unavailable::FormationsFailed {
                formation,
                reason: format!("not recorded in a {mode} recording"),
            },
        }));
    };
    Ok(Ok(
        if row.leader != 0 && row.hq_provider != 0 && side.committed.contains(&row.hq_provider) {
            row.hq_provider
        } else {
            0
        },
    ))
}
