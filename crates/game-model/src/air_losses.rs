pub const CAUSES: [&str; 6] = [
    "Aircraft combat",
    "Anti-air / raid effect",
    "Air accidents",
    "Airbase bombing",
    "Train anti-air",
    "Kamikaze anti-air",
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
        assert_eq!(cause_name(1), Some("Aircraft combat"));
        assert_eq!(cause_name(3), Some("Air accidents"));
        assert_eq!(cause_name(6), Some("Kamikaze anti-air"));
        assert_eq!(cause_name(7), None);
    }
}
