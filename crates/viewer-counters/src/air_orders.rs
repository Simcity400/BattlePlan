use replay_data::rows::{AirWingRow, tables};
use replay_frame::frame::DecodedFrame;

pub(crate) const TRANSFER_SOUND: &str = "order_airwing_effect";
pub(crate) const ACCEPTED_SOUND: &str = "select_aircraft";
pub(crate) const INVALID_SOUND: &str = "order_invalid_effect";
pub const CONFIRMATION_TITLE: &str = "AIRWING_ATTACHED_MANUAL_ORDER_TITLE";
pub const CONFIRMATION_DESCRIPTION: &str = "AIRWING_ATTACHED_MANUAL_ORDER_DESC";

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Response {
    pub sounds: Vec<&'static str>,
    pub confirmation: bool,
    pub refused: Vec<String>,
}

fn selected<'a>(frame: &'a DecodedFrame, wings: &[u64]) -> Result<Vec<&'a AirWingRow>, String> {
    let rows = frame.complete::<tables::AirWings>().map_err(|error| format!("air orders: {error}"))?;
    wings
        .iter()
        .map(|&id| {
            rows.binary_search_by_key(&id, |row| row.id)
                .map(|at| &rows[at])
                .map_err(|_| format!("air orders: selected wing {id} is absent from AirWings"))
        })
        .collect()
}

fn attached(wing: &AirWingRow) -> Result<bool, String> {
    match wing.attached_orders_group {
        Some(group) => Ok(group != 0),
        None => Err(format!("air orders: wing {}'s attached orders group is unavailable", wing.id)),
    }
}

pub fn base_right_click(frame: &DecodedFrame, wings: &[u64]) -> Response {
    let mut response = Response { sounds: vec![TRANSFER_SOUND], ..Response::default() };
    match selected(frame, wings).and_then(|rows| rows.into_iter().try_fold(false, |any, wing| Ok(any | attached(wing)?))) {
        Ok(confirmation) => response.confirmation = confirmation,
        Err(why) => response.refused.push(why),
    }
    response
}

pub fn region_right_click(
    frame: &DecodedFrame,
    wings: &[u64],
    region: u32,
    modifier: bool,
    checks: impl FnOnce() -> Vec<Result<bool, String>>,
) -> Response {
    let mut response = Response::default();
    if wings.is_empty() {
        return response;
    }
    let rows = match selected(frame, wings) {
        Ok(rows) => rows,
        Err(why) => {
            response.refused.push(why);
            return response;
        }
    };
    if modifier {
        response.sounds = rows.iter().filter(|wing| wing.mission_region == Some(region)).map(|_| ACCEPTED_SOUND).collect();
        return response;
    }
    for (wing, check) in rows.into_iter().zip(checks()) {
        match check {
            Ok(true) => {
                response.sounds.push(ACCEPTED_SOUND);
                match attached(wing) {
                    Ok(attached) => response.confirmation |= attached,
                    Err(why) => response.refused.push(why),
                }
            }
            Ok(false) => response.sounds.push(INVALID_SOUND),
            Err(why) => response.refused.push(format!("air orders: wing {}'s assignment sound is withheld: {why}", wing.id)),
        }
    }
    response
}
