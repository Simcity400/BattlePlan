pub fn adds<'a>(shown: Option<&str>, tip: &'a str) -> Option<&'a str> {
    let tip_said = tip.trim();
    let repeats = shown.is_some_and(|shown| shown.trim().eq_ignore_ascii_case(tip_said));
    (!tip_said.is_empty() && !repeats).then_some(tip)
}

#[cfg(test)]
mod tests {
    use super::adds;

    #[test]
    fn a_tooltip_appears_only_when_it_adds_to_the_label_on_screen() {
        assert_eq!(adds(Some("Every Country"), "Every Country"), None, "a label shown whole needs no tooltip that repeats it");
        assert_eq!(adds(Some("Top 10"), "top 10 "), None, "case and spacing do not make a repeat new");
        assert_eq!(adds(None, "Cards"), Some("Cards"), "a chip folded to its icon names itself on hover");
        assert_eq!(adds(Some("3"), "Germany, Italy and Japan"), Some("Germany, Italy and Japan"), "a tooltip that says more than the label stays");
        assert_eq!(adds(Some("Day"), ""), None);
    }
}
