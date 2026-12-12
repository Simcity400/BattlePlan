pub const FROM_FIRST_READ: &[&str] = &[
    "air.bombing",
    "air.bombing-totals",
    "air.losses",
    "land.division-choices",
    "land.leader-career",
    "land.leader-choices",
    "naval.losses",
    "naval.sunk-classes",
    "politics.power-spending",
    "production.construction",
    "production.losses",
    "production.produced",
    "production.produced-models",
    "production.produced-types",
    "production.spending",
];

pub fn from_first_read(dataset: &str) -> bool {
    FROM_FIRST_READ.contains(&dataset)
}

pub fn since_words(day: &str) -> (String, String) {
    (format!("Counted Since {day}"), format!("The recording began on {day}, after the campaign did, so nothing before then is counted"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_ledgers_counted_from_the_recordings_first_read_are_named_once_and_say_where_counting_began() {
        let mut sorted = FROM_FIRST_READ.to_vec();
        sorted.sort_unstable();
        sorted.dedup();
        assert_eq!(sorted, FROM_FIRST_READ, "each ledger once, in order");
        assert!(from_first_read("naval.losses") && !from_first_read("wars.casualty-totals"), "the game's own cumulative counters are read again whole, so they are not counted from the first read");
        assert_eq!(since_words("14 Apr 1939").0, "Counted Since 14 Apr 1939");
    }
}
