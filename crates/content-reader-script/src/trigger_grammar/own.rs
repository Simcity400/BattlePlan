
use super::{Node, Shaper};
use crate::native::{Field, Shape};

impl Shaper<'_> {
    pub(super) fn own_value(&self, token: u32, address: u64, field: &Field<'_>) -> Shape<Node> {
        let class = |shape: fn(Node) -> Shape<Node>| match crate::trigger_keys::key_reader(token) {
            Ok(reader) => shape(Node::Class(token, reader)),
            Err(why) => Shape::Unsettled(why),
        };
        match address {
            0x1404540c0 | 0x141446060 | 0x14049F250 | 0x14049F6A0 | 0x14049FAF0 | 0x14049FF40
            | 0x1404A0390 => class(Shape::Body),
            0x140454140 | 0x140454290 | 0x140454870 | 0x1414461e0 | 0x14046ACF0 | 0x14046ADF0 => {
                class(Shape::ObjectIfOpen)
            }
            0x140490D60 => Shape::RawList,
            0x14056E240 => Shape::Expression,
            0x140454190 | 0x1404545b0 | 0x140454860 | 0x1404C1810 => Shape::One,
            0x140490D00 => Shape::Current,
            0x1404540d0 if field.opens() => Shape::SkipIfOpen,
            0x1404540d0 => Shape::One,
            0x140477CA0
                if matches!(
                    field.operator,
                    content_reader_parser::parser::Operator::Less | content_reader_parser::parser::Operator::Greater
                ) =>
            {
                Shape::One
            }
            0x140477CA0 => class(Shape::Body),
            0x140477CC0 if field.opens() => class(Shape::Body),
            0x140477CC0 => Shape::One,
            0x140497D20 if !field.opens() => Shape::One,
            _ => Self::refuse_reader(address, field.key.c_str()),
        }
    }
}

#[cfg(feature = "test-support")]
mod test_readers {
    use crate::{test_game::TriggerShape, trigger_keys::Reader};

    pub(super) const FLAG_VALUE: u64 = 0x1414461e0;
    pub(super) const FLAG_FIELDS: u64 = 0x1405972d0;
    const TRAIT_VALUE: u64 = 0x140477CC0;
    const TRAIT_FIELDS: u64 = 0x140319F20;
    const AVAILABILITY_FIELDS: u64 = 0x140477D90;
    const COUNT_VALUE: u64 = 0x140477CA0;
    const COUNT_FIELDS: u64 = 0x140477D70;

    impl TriggerShape {
        pub(crate) fn readers(self) -> (Reader, u64) {
            match self {
                Self::Flag => (Reader::Own(FLAG_VALUE), FLAG_FIELDS),
                Self::OrganisationTrait => (Reader::Own(TRAIT_VALUE), TRAIT_FIELDS),
                Self::OrganisationTraitAvailability => (Reader::Own(TRAIT_VALUE), AVAILABILITY_FIELDS),
                Self::CompletedOrganisationTraitCount => (Reader::Own(COUNT_VALUE), COUNT_FIELDS),
                Self::VariableExpression => (Reader::Body, super::super::body_keys::VARIABLE_EXPRESSION_FIELDS),
            }
        }
    }
}


