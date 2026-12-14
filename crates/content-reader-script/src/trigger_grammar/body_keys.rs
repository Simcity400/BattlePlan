
use super::{Node, Shaper};
use engine_executable::fixed_tokens::{self, FixedToken::*};
use crate::native::{Field, Shape};

impl Shaper<'_> {
    pub(super) fn body_value_needs_names(token: u32, keyword: Option<&[u8]>) -> bool {
        matches!(
            (fixed_tokens::of(token).ok().flatten(), keyword),
            (Some(NonDamagedBuildingLevelTrigger | AnyProvinceBuildingLevelTrigger), Some(b"building"))
        )
    }

    pub(super) fn body_value(&mut self, token: u32, field: &Field<'_>, key: Option<&[u8]>) -> Shape<Node> {
        let selector = match fixed_tokens::of(token) {
            Ok(selector) => selector,
            Err(why) => return Shape::Unsettled(why.to_owned()),
        };
        match (selector, key) {
            (Some(AnyCountryOfTrigger | AnyCountryWithOriginalTagOfTrigger | AnyOtherCountryOfTrigger | AnyOtherCountryWithOriginalTagOfTrigger | AllCountryOfTrigger), Some(b"target")) if field.opens() => {
                Shape::ValueList
            }
            (Some(AnyStateOfTrigger), Some(b"target")) if field.opens() => Shape::ValueList,
            (Some(HasResourcesInCollectionTrigger | AnyCollectionElementTrigger | AllCollectionElementsTrigger | CollectionContainsTrigger), Some(b"collection")) => Self::collection(field),
            (Some(CollectionContainsTrigger), Some(b"countries")) if field.opens() => Shape::ValueList,
            (Some(IsPowerBalanceInRangeTrigger | HasPowerBalanceTrigger | IsPowerBalanceSideActiveTrigger | HasPowerBalanceModifierTrigger | PowerBalanceValueTrigger | PowerBalanceDailyChangeTrigger | PowerBalanceWeeklyChangeTrigger), Some(b"id"))
            | (Some(IsPowerBalanceInRangeTrigger), Some(b"range"))
            | (Some(IsPowerBalanceSideActiveTrigger), Some(b"side")) => Shape::Current,
            (Some(NumPlanesStationedInRegionsTrigger), Some(b"regions"))
            | (Some(HasResourcesRightsTrigger), Some(b"resources"))
            | (Some(NumDivisionsInStatesTrigger | NumBattalionsInStatesTrigger), Some(b"states" | b"types" | b"exclude")) => Shape::RawList,
            (Some(NavalStrengthComparisonTrigger), Some(b"sub_unit_def_weights")) => Shape::Object(Node::ScalarFields),
            (Some(HasAvailableIdeaWithTraitsTrigger | HasAllowedIdeaWithTraitsTrigger), Some(b"idea" | b"ignore")) if field.opens() => Shape::RawList,
            (Some(AmountTakenIdeasTrigger), Some(b"categories" | b"slots")) if field.opens() => Shape::CheckedList {
                stores_value: false,
            },
            (Some(NonDamagedBuildingLevelTrigger), Some(b"building")) => self.building(field, false, 0x140491A40),
            (Some(ArmyManpowerInStateTrigger | DivisionsInBorderStateTrigger), Some(b"type")) if field.opens() => Shape::Skip,
            (Some(CareerProfileCheckRatioTrigger | CareerProfileCheckPlaythroughRatioTrigger), Some(b"compare")) if !comparison(field) => Shape::Skip,
            (Some(AnyProvinceBuildingLevelTrigger), Some(b"province")) => Shape::Object(Node::KeyReader(0x140491320)),
            (Some(AnyProvinceBuildingLevelTrigger), Some(b"building")) => self.building(field, true, 0x140491100),
            (Some(AnyProvinceBuildingLevelTrigger), Some(b"level"))
                if !matches!(
                    field.operator,
                    content_reader_parser::parser::Operator::Less | content_reader_parser::parser::Operator::Greater
                ) =>
            {
                Shape::Skip
            }
            (Some(HasLicenseTrigger), Some(b"equipment")) => Shape::Object(Node::KeyReader(0x1414C4850)),
            (Some(CanBuildRailwayTrigger | HasRailwayConnectionTrigger), Some(b"path")) => Shape::RawList,
            (Some(CanBuildRailwayTrigger | HasRailwayConnectionTrigger), Some(b"controller_priority")) => Shape::Object(Node::Mtth),
            (Some(CollectionSizeTrigger), Some(b"input")) | (Some(CountInCollectionTrigger), Some(b"collection")) => Self::collection(field),
            (Some(CountInCollectionTrigger), Some(b"buildings")) => Shape::RawList,
            (Some(CountInCollectionTrigger), Some(b"unit_category")) if field.opens() => {
                Shape::CheckedList { stores_value: true }
            }
            (Some(CountInCollectionTrigger), Some(b"unit")) if field.opens() => Shape::Skip,
            _ => Shape::One,
        }
    }

    pub(super) fn native_key(&mut self, address: u64, field: &Field<'_>, key: Option<&[u8]>) -> Shape<Node> {
        match address {
            0x14045AC70 if !matches!(key, Some(b"tooltip" | b"var")) && field.opens() => {
                Shape::Expression
            }
            0x14045AC70 | 0x140456ff0 | 0x140457940 | 0x14045A7F0 | 0x14045FF80
            | 0x140491C10 | 0x140458040 | 0x1403C9110 | 0x140457BC0
            | 0x1404571a0 | 0x140457AB0 | 0x14045A250 | 0x1404A0810
            | 0x140477D70 => Shape::One,
            0x140456DB0 | 0x14045FD00 if key == Some(b"compare") && !comparison(field) => {
                Shape::Skip
            }
            0x140456DB0 | 0x14045FD00 => Shape::One,
            0x1403CC550 if key == Some(b"var_list") => Shape::List,
            0x1403CC550 => Shape::One,
            0x1403CC150 if key == Some(b"text") => Shape::RawText,
            0x1403CC150 => Shape::One,
            0x140491320
                if matches!(
                    key,
                    Some(
                        b"id"
                            | b"all_provinces"
                            | b"limit_to_coastal"
                            | b"limit_to_border"
                            | b"limit_to_naval_base"
                            | b"limit_to_victory_point"
                    )
                ) =>
            {
                Shape::One
            }
            0x1414C4850
                if matches!(
                    key,
                    Some(
                        b"type"
                            | b"version"
                            | b"creator"
                            | b"create_if_missing"
                            | b"version_name"
                            | b"license_creator"
                    )
                ) =>
            {
                Shape::One
            }
            0x140491320 | 0x1414C4850 => Shape::Skip,
            0x140A6A4C0 if key == Some(b"name") => Shape::ObjectIfOpen(Node::BoundLocalization),
            0x140A6A4C0 if key == Some(b"operators") && field.opens() => {
                Shape::Statements(Node::CollectionOperator)
            }
            0x140A6A4C0 if key == Some(b"input") => Shape::One,
            0x140A6A4C0 => Shape::Skip,
            _ => Self::refuse_reader(address, field.key.c_str()),
        }
    }

    pub(super) fn collection_operator(&mut self, field: &Field<'_>, key: Option<&[u8]>) -> Shape<Node> {
        if field.key.text.is_empty() {
            return if field.opens() {
                Shape::Skip
            } else {
                Shape::One
            };
        }
        match key {
            Some(b"limit") => Shape::Body(Node::Trigger),
            Some(
                b"country_and_all_subjects"
                | b"owned_states"
                | b"controlled_states"
                | b"faction_members",
            ) => Shape::RawSkip,
            _ => Shape::Skip,
        }
    }

    fn collection(field: &Field<'_>) -> Shape<Node> {
        if field.opens() {
            Shape::Object(Node::KeyReader(0x140A6A4C0))
        } else {
            Shape::One
        }
    }

    fn building(&self, field: &Field<'_>, provincial: bool, address: u64) -> Shape<Node> {
        let Some(names) = self.names else {
            return Self::refuse_reader(address, field.key.c_str());
        };
        let name = field.value.lookup().map(|name| name.to_ascii_lowercase());
        match name.and_then(|name| names.province_buildings.get(&name).copied()) {
            Some(Some(value)) if value == provincial => Shape::One,
            Some(None) => Shape::Unsettled(format!(
                "ambiguous provincial building in {} ({address:X})",
                String::from_utf8_lossy(field.key.c_str())
            )),
            _ => Shape::Skip,
        }
    }
}

fn comparison(field: &Field<'_>) -> bool {
    matches!(
        field.value_keyword().as_deref(),
        Some(
            b"greater_than"
                | b"less_than"
                | b"equals"
                | b"not_equals"
                | b"greater_than_or_equals"
                | b"less_than_or_equals"
        )
    )
}

#[cfg(any(test, feature = "test-support"))]
pub(super) const VARIABLE_EXPRESSION_FIELDS: u64 = 0x14045AC70;

#[cfg(test)]
mod tests;
