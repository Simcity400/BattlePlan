pub fn adds<'a>(shown: Option<&str>, tip: &'a str) -> Option<&'a str> {
    let tip_said = tip.trim();
    let repeats = shown.is_some_and(|shown| shown.trim().eq_ignore_ascii_case(tip_said));
    (!tip_said.is_empty() && !repeats).then_some(tip)
}
