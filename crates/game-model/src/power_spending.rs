pub const IDEA_CATEGORY: &str = "ideas:";

const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

pub fn category_icon(category: &str) -> Option<&'static str> {
    Some(match category {
        "advisors" | "ideas" => "pol_idea",
        "laws" => "change_government",
        "decisions" => "decision_icon_small",
        "diplomacy" => "war_score",
        "dailyCosts" => "pol_power",
        "organisationUpkeep" => "industry_texticon",
        "scriptEffects" => "icons_mods",
        "autonomy" => "autonomy_texticon",
        "scientists" => "research_icon",
        "traits" => "doctrine_mastery",
        "promotions" => "hq_texticon",
        "tactics" => "in_combat",
        "raids" => "generic_war_escalation_text_icon",
        idea if idea.starts_with(IDEA_CATEGORY) => "pol_idea",
        _ => return None,
    })
}

pub fn marker_dating(payment_hour: Option<i32>, read: i32, earliest: i32, renewed: bool, payments: u32) -> (i32, bool, Option<i32>) {
    let own = payment_hour.filter(|&hour| renewed && hour >= earliest);
    let since = (payments > 1).then_some(earliest);
    (own.unwrap_or(read), own.is_some(), since)
}

pub fn format_hour_date(hour: i32) -> String {
    match game_base::calendar::game_date(hour) {
        Some(d) => {
            let month = MONTHS.get(usize::from(d.month.saturating_sub(1))).copied().unwrap_or("Jan");
            format!("{} {month} {}", d.day, d.year)
        }
        None => format!("hour {hour}"),
    }
}

pub fn format_fixed_trimmed(raw: i64, decimals: u8) -> String {
    let negative = raw < 0;
    let abs = raw.unsigned_abs();
    let scale = 10u64.pow(u32::from(decimals));
    let whole = abs / scale;
    let frac = abs % scale;
    let prefix = if negative { "\u{2212}" } else { "" };
    if decimals == 0 || frac == 0 {
        return format!("{prefix}{whole}");
    }
    let width = usize::from(decimals);
    let mut frac_str = format!("{frac:0width$}");
    while frac_str.ends_with('0') {
        frac_str.pop();
    }
    format!("{prefix}{whole}.{frac_str}")
}

pub fn format_spend_charge(raw: i64, decimals: u8) -> String {
    format!("\u{2212}{}", format_fixed_trimmed(raw.abs(), decimals))
}

pub fn format_spend_title(title: &str, charge_raw: Option<i64>, decimals: u8) -> String {
    match charge_raw {
        Some(raw) => format!("{title} ({})", format_spend_charge(raw, decimals)),
        None => title.to_owned(),
    }
}

pub fn format_spend_detail(category: &str, payments: u32, unknown: u32, dated: bool, since: Option<i32>, read: i32) -> String {
    if payments > 1 {
        let mut out = format!("{category} \u{00b7} {payments} payments");
        if unknown > 0 {
            out.push_str(&format!(", {unknown} without recorded cost"));
        }
        if let Some(from) = since {
            out.push_str(&format!(" since {}", format_hour_date(from)));
        }
        return out;
    }
    let mut parts = vec![category.to_owned()];
    if unknown > 0 {
        parts.push("cost not recorded".to_owned());
    }
    if !dated {
        parts.push(format!("made by {}", format_hour_date(read)));
    }
    parts.join(" \u{00b7} ")
}

#[cfg(test)]
mod tests {
    use super::{category_icon, format_spend_charge, format_spend_detail, format_spend_title, marker_dating};

    #[test]
    fn a_spending_category_names_its_text_icon_and_an_idea_category_shares_the_ideas_icon() {
        assert_eq!(category_icon("ideas:zz_council"), category_icon("ideas"));
        assert_eq!(category_icon("advisors"), category_icon("ideas"));
        assert!(category_icon("laws").is_some_and(|icon| Some(icon) != category_icon("ideas")));
        assert_eq!(category_icon("notIdentified"), None, "a category with no icon has none, never a stand-in");
        assert_eq!(category_icon("focus"), None);
    }

    #[test]
    fn spend_marker_dating_and_formatting_follow_the_game_rules() {
        assert_eq!(marker_dating(Some(105), 110, 100, true, 1), (105, true, None));
        assert_eq!(marker_dating(Some(95), 110, 100, true, 1), (110, false, None));
        assert_eq!(marker_dating(Some(105), 110, 100, false, 2), (110, false, Some(100)));
        assert_eq!(marker_dating(None, 110, 100, true, 3), (110, false, Some(100)));
        assert_eq!(format_spend_charge(15_000_000, 5), "\u{2212}150");
        assert_eq!(format_spend_charge(1_250_000, 5), "\u{2212}12.5");
        assert_eq!(format_spend_title("Hire advisor", Some(15_000_000), 5), "Hire advisor (\u{2212}150)");
        assert_eq!(format_spend_title("Hire advisor", None, 5), "Hire advisor");
        assert_eq!(format_spend_detail("Advisors", 1, 0, true, None, 110), "Advisors");
        assert_eq!(format_spend_detail("Advisors", 1, 1, true, None, 110), "Advisors \u{00b7} cost not recorded");
        assert!(format_spend_detail("Advisors", 3, 1, false, Some(60_759_360), 60_759_400).contains("3 payments, 1 without recorded cost since"));
    }
}
