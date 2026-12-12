pub const CAUSES: [&str; 6] = [
    "Aircraft Combat",
    "Anti-Air / Raid Effect",
    "Air Accidents",
    "Airbase Bombing",
    "Train Anti-Air",
    "Kamikaze Anti-Air",
];

pub fn cause_name(cause: u32) -> Option<&'static str> {
    cause.checked_sub(1).and_then(|at| CAUSES.get(at as usize)).copied()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn proved_air_loss_causes_name_one_through_six_and_refuse_others() {
        assert_eq!(cause_name(0), None);
        assert_eq!(cause_name(1), Some("Aircraft Combat"));
        assert_eq!(cause_name(3), Some("Air Accidents"));
        assert_eq!(cause_name(6), Some("Kamikaze Anti-Air"));
        assert_eq!(cause_name(7), None);
    }
}
