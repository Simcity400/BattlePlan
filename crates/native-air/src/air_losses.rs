pub const CAUSES: [&str; 6] = [
    "Aircraft Combat",
    "Anti-Air / Raid Effect",
    "Air Accidents",
    "Airbase Bombing",
    "Train Anti-Air",
    "Kamikaze Anti-Air",
];

pub(crate) fn cause_name(cause: u32) -> Option<&'static str> {
    cause.checked_sub(1).and_then(|at| CAUSES.get(at as usize)).copied()
}
