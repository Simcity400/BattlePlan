use engine_reference_values::fixed_tokens::FixedToken;

pub const NAVAL_BLOCKADE: u32 = FixedToken::NavalBlockadeRelation.id();
pub const AIR_BASE_ACCESS: u32 = FixedToken::AirBaseAccessRelation.id();
pub const OFFER_AIR_BASE_ACCESS: u32 = FixedToken::OfferAirBaseAccessRelation.id();
pub const GUARANTEE: u32 = FixedToken::GuaranteeRelation.id();
pub const MILITARY_ACCESS: u32 = FixedToken::MilitaryAccessRelation.id();
pub const OFFER_MILITARY_ACCESS: u32 = FixedToken::OfferMilitaryAccessRelation.id();
pub const IMPROVE_RELATIONS: u32 = FixedToken::ImproveRelationsRelation.id();
pub const NON_AGGRESSION_PACT: u32 = FixedToken::NonAggressionPactRelation.id();
pub const BOOST_PARTY_POPULARITY: u32 = FixedToken::BoostPartyPopularityRelation.id();
pub const LEND_LEASE: u32 = FixedToken::LendLeaseRelation.id();
pub const EMBARGO: u32 = FixedToken::EmbargoRelation.id();
pub const EQUIPMENT_PURCHASE: u32 = FixedToken::EquipmentPurchaseRelation.id();
pub const MARKET_ACCESS_RIGHTS: u32 = FixedToken::MarketAccessRightsRelation.id();
pub const ATTACHE: u32 = FixedToken::AttacheRelation.id();
pub const DOCKING_RIGHTS: u32 = FixedToken::DockingRightsRelation.id();
pub const OFFER_DOCKING_RIGHTS: u32 = FixedToken::OfferDockingRightsRelation.id();
pub const LICENCE_PRODUCTION_ACCESS: u32 = FixedToken::LicenceProductionAccessRelation.id();

pub const RELATIONS: [FixedToken; 17] = [
    FixedToken::NavalBlockadeRelation,
    FixedToken::AirBaseAccessRelation,
    FixedToken::OfferAirBaseAccessRelation,
    FixedToken::GuaranteeRelation,
    FixedToken::MilitaryAccessRelation,
    FixedToken::OfferMilitaryAccessRelation,
    FixedToken::ImproveRelationsRelation,
    FixedToken::NonAggressionPactRelation,
    FixedToken::BoostPartyPopularityRelation,
    FixedToken::LendLeaseRelation,
    FixedToken::EmbargoRelation,
    FixedToken::EquipmentPurchaseRelation,
    FixedToken::MarketAccessRightsRelation,
    FixedToken::AttacheRelation,
    FixedToken::DockingRightsRelation,
    FixedToken::OfferDockingRightsRelation,
    FixedToken::LicenceProductionAccessRelation,
];

pub const PACT_TOKENS: [u32; 10] = [
    NON_AGGRESSION_PACT,
    GUARANTEE,
    MILITARY_ACCESS,
    DOCKING_RIGHTS,
    AIR_BASE_ACCESS,
    EMBARGO,
    NAVAL_BLOCKADE,
    ATTACHE,
    LICENCE_PRODUCTION_ACCESS,
    MARKET_ACCESS_RIGHTS,
];

pub const MARKET_ACCESS_TITLE: &str = "INTERNATIONAL_MARKET_MARKET_ACCESS_OVERVIEW_TITLE";

pub fn shown_title_key(token: u32) -> Option<&'static str> {
    (token == MARKET_ACCESS_RIGHTS).then_some(MARKET_ACCESS_TITLE)
}

pub fn relation_title_key(token: u32, spelling: &str) -> Result<&'static str, String> {
    let key = match token {
        NAVAL_BLOCKADE => "DIPLOMACY_NAVAL_BLOCKADE_TITLE",
        AIR_BASE_ACCESS | OFFER_AIR_BASE_ACCESS => "DIPLOMACY_AIR_BASE_ACCESS",
        GUARANTEE => "DIPLOMACY_GUARANTEE_TITLE",
        MILITARY_ACCESS | OFFER_MILITARY_ACCESS => "DIPLOMACY_MILACC",
        IMPROVE_RELATIONS => "DIPLOMACY_IMPROVERELATION_TITLE",
        NON_AGGRESSION_PACT => "DIPLOMACY_NONAGGRESSIONPACT",
        EMBARGO => "DIPLOMACY_EMBARGO_TITLE",
        MARKET_ACCESS_RIGHTS => "DIPLOMACY_INTERNATIONAL_MARKET_ACCESS_RIGHTS",
        ATTACHE => "DIPLOMACY_SEND_ATTACHE",
        DOCKING_RIGHTS | OFFER_DOCKING_RIGHTS => "DIPLOMACY_DOCKING_RIGHTS",
        LICENCE_PRODUCTION_ACCESS => "DIPLOMACY_LICACC",
        BOOST_PARTY_POPULARITY => {
            return Err(format!("Relation {spelling}: its ideology-group title operand is not recorded (count: 1)"));
        }
        LEND_LEASE | EQUIPMENT_PURCHASE => {
            return Err(format!("Relation {spelling}: its relation-name selector supplies no title; action titles are not relation names (count: 1)"));
        }
        _ => {
            return Err(format!("Relation {spelling}: its in-game title selector is not supported (count: 1)"));
        }
    };
    Ok(key)
}

pub fn pact_kind_words(token: u32) -> Option<&'static str> {
    Some(match canonical_pact_kind(token)? {
        NON_AGGRESSION_PACT => "Non-Aggression Pact",
        GUARANTEE => "Guarantee",
        MILITARY_ACCESS => "Military Access",
        DOCKING_RIGHTS => "Docking Rights",
        AIR_BASE_ACCESS => "Air Base Access",
        MARKET_ACCESS_RIGHTS => "Market Access",
        EMBARGO => "Embargo",
        NAVAL_BLOCKADE => "Naval Blockade",
        ATTACHE => "Attaché",
        LICENCE_PRODUCTION_ACCESS => "Licence Production Access",
        _ => return None,
    })
}

pub fn is_elsewhere_pact(token: u32) -> bool {
    matches!(token, LEND_LEASE | EQUIPMENT_PURCHASE | IMPROVE_RELATIONS)
}

pub fn is_mutual_pact(token: u32) -> bool {
    matches!(token, NON_AGGRESSION_PACT | MARKET_ACCESS_RIGHTS)
}

pub fn incoming_first_pact(token: u32) -> bool {
    matches!(token, EMBARGO | NAVAL_BLOCKADE)
}

pub fn canonical_pact_kind(token: u32) -> Option<u32> {
    if is_elsewhere_pact(token) {
        return None;
    }
    Some(match token {
        OFFER_MILITARY_ACCESS => MILITARY_ACCESS,
        OFFER_DOCKING_RIGHTS => DOCKING_RIGHTS,
        OFFER_AIR_BASE_ACCESS => AIR_BASE_ACCESS,
        other => other,
    })
}

pub fn normalize_pact(token: u32, first: u32, second: u32) -> Option<(u32, u32, u32)> {
    if is_elsewhere_pact(token) || first == second {
        return None;
    }
    match token {
        OFFER_MILITARY_ACCESS => Some((MILITARY_ACCESS, second, first)),
        OFFER_DOCKING_RIGHTS => Some((DOCKING_RIGHTS, second, first)),
        OFFER_AIR_BASE_ACCESS => Some((AIR_BASE_ACCESS, second, first)),
        NON_AGGRESSION_PACT | MARKET_ACCESS_RIGHTS => Some((token, first.min(second), first.max(second))),
        other => Some((other, first, second)),
    }
}

pub fn pact_kind_order(token: u32) -> usize {
    PACT_TOKENS.iter().position(|&t| t == token).unwrap_or(PACT_TOKENS.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn diplomacy_normalizes_offers_mutual_pacts_elsewhere_and_refuses_unknown_titles() {
        assert_eq!(normalize_pact(OFFER_MILITARY_ACCESS, 2, 5), Some((MILITARY_ACCESS, 5, 2)));
        assert_eq!(normalize_pact(OFFER_DOCKING_RIGHTS, 2, 5), Some((DOCKING_RIGHTS, 5, 2)));
        assert_eq!(normalize_pact(OFFER_AIR_BASE_ACCESS, 2, 5), Some((AIR_BASE_ACCESS, 5, 2)));
        assert_eq!(normalize_pact(NON_AGGRESSION_PACT, 7, 3), Some((NON_AGGRESSION_PACT, 3, 7)));
        assert_eq!(normalize_pact(GUARANTEE, 7, 3), Some((GUARANTEE, 7, 3)));
        assert_eq!(normalize_pact(GUARANTEE, 3, 3), None);
        assert_eq!(normalize_pact(LEND_LEASE, 1, 2), None);
        assert_eq!(normalize_pact(MARKET_ACCESS_RIGHTS, 7, 3), Some((MARKET_ACCESS_RIGHTS, 3, 7)), "market access is shared by both countries, so it is one pact whichever side the game files it under");
        assert_eq!(normalize_pact(EQUIPMENT_PURCHASE, 1, 2), None);
        assert_eq!(normalize_pact(IMPROVE_RELATIONS, 1, 2), None);
        assert_eq!(normalize_pact(999_001, 4, 9), Some((999_001, 4, 9)));

        assert!(is_mutual_pact(NON_AGGRESSION_PACT) && is_mutual_pact(MARKET_ACCESS_RIGHTS));
        assert_eq!(shown_title_key(MARKET_ACCESS_RIGHTS), Some(MARKET_ACCESS_TITLE), "the relation's own title key holds no text in the game, so its pacts take the game's Market Access title");
        assert!(!is_mutual_pact(GUARANTEE));
        assert!(incoming_first_pact(EMBARGO));
        assert!(incoming_first_pact(NAVAL_BLOCKADE));
        assert!(!incoming_first_pact(GUARANTEE));

        assert_eq!(relation_title_key(NON_AGGRESSION_PACT, "ignored"), Ok("DIPLOMACY_NONAGGRESSIONPACT"));
        assert_eq!(relation_title_key(OFFER_MILITARY_ACCESS, "ignored"), Ok("DIPLOMACY_MILACC"));
        assert!(relation_title_key(BOOST_PARTY_POPULARITY, "boost").is_err_and(|e| e.contains("ideology-group")));
        assert!(relation_title_key(LEND_LEASE, "ll").is_err_and(|e| e.contains("no title")));
        assert!(relation_title_key(999_001, "mod_pact").is_err_and(|e| e.contains("mod_pact") && e.contains("count: 1")));
        assert!(pact_kind_order(NON_AGGRESSION_PACT) < pact_kind_order(GUARANTEE));
        assert_eq!(pact_kind_order(999_001), PACT_TOKENS.len());
    }
}
