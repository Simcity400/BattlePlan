pub mod subject;
pub mod status;

use engine_native_parts::{
    cair_base_access_relation,
    cattache_relation,
    cboost_party_popularity_relation,
    cdocking_rights_relation,
    cembargo_relation,
    cequipment_purchase_relation,
    cguarantee_relation,
    cimprove_relations_relation,
    clend_lease_relation,
    clicence_production_access_relation,
    cmarket_access_rights_relation,
    cmilitary_access_relation,
    cnaval_blockade_relation,
    cnon_aggression_pact_relation,
    coffer_air_base_access_relation,
    coffer_docking_rights_relation,
    coffer_military_access_relation,
};
use crate::{crelation::subject as csubject_relation, cwar_relation};
use engine_sites::{FixedToken, Rva};

pub const TYPE_ID: usize = 0x08;
pub const FIRST_COUNTRY: usize = 0x10;
pub const SECOND_COUNTRY: usize = 0x14;
pub const START_HOUR: usize = 0x20;
pub const START_DATE: usize = 0x18;
pub const END_HOUR: usize = 0x38;
pub const CANCEL: usize = 0x48;
pub const RETIRED: usize = 0x49;

pub const CONSTRUCTOR_RVA: Rva = Rva(0x00d7_9400);

pub const CLASSES: [(Rva, FixedToken); 19] = [
    (cnaval_blockade_relation::VTABLE_RVA, FixedToken::NavalBlockadeRelation),
    (cair_base_access_relation::VTABLE_RVA, FixedToken::AirBaseAccessRelation),
    (coffer_air_base_access_relation::VTABLE_RVA, FixedToken::OfferAirBaseAccessRelation),
    (cguarantee_relation::VTABLE_RVA, FixedToken::GuaranteeRelation),
    (cmilitary_access_relation::VTABLE_RVA, FixedToken::MilitaryAccessRelation),
    (cimprove_relations_relation::VTABLE_RVA, FixedToken::ImproveRelationsRelation),
    (cnon_aggression_pact_relation::VTABLE_RVA, FixedToken::NonAggressionPactRelation),
    (coffer_military_access_relation::VTABLE_RVA, FixedToken::OfferMilitaryAccessRelation),
    (csubject_relation::VTABLE_RVA, FixedToken::SubjectRelation),
    (cboost_party_popularity_relation::VTABLE_RVA, FixedToken::BoostPartyPopularityRelation),
    (clend_lease_relation::VTABLE_RVA, FixedToken::LendLeaseRelation),
    (cembargo_relation::VTABLE_RVA, FixedToken::EmbargoRelation),
    (cequipment_purchase_relation::VTABLE_RVA, FixedToken::EquipmentPurchaseRelation),
    (cmarket_access_rights_relation::VTABLE_RVA, FixedToken::MarketAccessRightsRelation),
    (cwar_relation::VTABLE_RVA, FixedToken::WarRelation),
    (cattache_relation::VTABLE_RVA, FixedToken::AttacheRelation),
    (cdocking_rights_relation::VTABLE_RVA, FixedToken::DockingRightsRelation),
    (coffer_docking_rights_relation::VTABLE_RVA, FixedToken::OfferDockingRightsRelation),
    (clicence_production_access_relation::VTABLE_RVA, FixedToken::LicenceProductionAccessRelation),
];

pub(crate) const CLASS_VTABLES: [Rva; CLASSES.len()] = {
    let mut out = [CLASSES[0].0; CLASSES.len()];
    let mut index = 0;
    while index < CLASSES.len() {
        out[index] = CLASSES[index].0;
        index += 1;
    }
    out
};

pub(crate) fn class_type(vtable_rva: Rva) -> Option<FixedToken> {
    let mut index = 0;
    while index < CLASSES.len() {
        if CLASSES[index].0 == vtable_rva {
            return Some(CLASSES[index].1);
        }
        index += 1;
    }
    None
}

