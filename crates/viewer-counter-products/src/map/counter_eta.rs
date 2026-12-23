
use game_base::movement::unit::eta_hours;
use viewer_foundation::tooltip_text::tooltip_keys;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Arrival {
    pub days: i32,
    pub hours: i32,
}

pub(crate) fn map_arrival(remaining: i64) -> Arrival {
    let total = eta_hours(remaining) as i32;
    let days = total / 24;
    if days < 1 {
        Arrival {
            days: 0,
            hours: total,
        }
    } else {
        Arrival {
            days,
            hours: total % 24,
        }
    }
}

pub(crate) const ESTIMATED_SUFFIX: &str = " (estimated)";

pub fn sentence(
    localisation: &content_reader_localisation::localisation::Localisation,
    arrival: &Arrival,
    ours: bool,
) -> Result<String, String> {
    use content_reader_localisation::localisation::Argument;
    let key = match (arrival.days == 0, ours) {
        (true, true) => UNIT_MOVING_HOURS,
        (false, true) => UNIT_MOVING_DAYS_HOURS,
        (true, false) => UNIT_MOVING_HOURS_NONPLAYER,
        (false, false) => UNIT_MOVING_DAYS_HOURS_NONPLAYER,
    };
    let hours = ("HOURS", Argument::Int32(arrival.hours));
    let days = ("DAYS", Argument::Int32(arrival.days));
    let arguments: &[_] = if arrival.days == 0 {
        &[hours]
    } else {
        &[days, hours]
    };
    localisation
        .localise_with(key.as_bytes(), arguments)
        .map_err(|refusal| refusal.to_string())
}

pub(crate) fn estimated_sentence(
    localisation: &content_reader_localisation::localisation::Localisation,
    arrival: &Arrival,
    ours: bool,
) -> Result<String, String> {
    let text = sentence(localisation, arrival, ours)?;
    if text.is_empty() {
        Ok(text)
    } else {
        Ok(format!("{text}{ESTIMATED_SUFFIX}"))
    }
}

tooltip_keys! {
    UNIT_MOVING_HOURS = "UNIT_MOVING_HOURS",
    UNIT_MOVING_DAYS_HOURS = "UNIT_MOVING_DAYS_HOURS",
    UNIT_MOVING_HOURS_NONPLAYER = "UNIT_MOVING_HOURS_NONPLAYER",
    UNIT_MOVING_DAYS_HOURS_NONPLAYER = "UNIT_MOVING_DAYS_HOURS_NONPLAYER",
}
