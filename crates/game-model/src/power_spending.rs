pub const IDEA_CATEGORY: &str = "ideas:";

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

#[cfg(test)]
mod tests {
    use super::category_icon;

    #[test]
    fn a_spending_category_names_its_text_icon_and_an_idea_category_shares_the_ideas_icon() {
        assert_eq!(category_icon("ideas:zz_council"), category_icon("ideas"));
        assert_eq!(category_icon("advisors"), category_icon("ideas"));
        assert!(category_icon("laws").is_some_and(|icon| Some(icon) != category_icon("ideas")));
        assert_eq!(category_icon("notIdentified"), None, "a category with no icon has none, never a stand-in");
        assert_eq!(category_icon("focus"), None);
    }
}
