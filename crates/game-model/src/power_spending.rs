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
