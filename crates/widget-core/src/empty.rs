use scene_marks::Rect;

use crate::{Ctx, Intent};

#[derive(Clone, Default, PartialEq, Debug)]
pub struct Model;

impl crate::model::Codec for Model {
    fn encode(&self, _: &mut crate::model::Writer) {}
    fn decode(_: &mut crate::model::Reader<'_>) -> Result<Self, crate::model::CodecError> {
        Ok(Self)
    }
}

impl crate::Model for Model {
    type Delta = Model;
    fn diff(&self, _: &Self) -> Self::Delta { Model }
    fn change(&mut self, _: &Self::Delta) -> Result<(), crate::model::DeltaError> { Ok(()) }
    fn check(&self) -> Result<(), crate::Refusal> { Ok(()) }
    fn admits(&self, _: &Self::Delta) -> Result<(), crate::Refusal> { Ok(()) }
}

pub struct Family;

impl crate::Family for Family {
    type Model = Model;
    type State = ();
    type Layout = ();
    type Target = ();
    fn layout(_: &Self::Model, _: Option<&Self::Model>, _: &(), _: Rect, _: &Ctx<'_>, _: Option<crate::Previous<'_, Self>>) {}
    fn marks(_: &Self::Model, _: &(), _: &(), _: &Ctx<'_>, _: &mut crate::Out<()>) {}
    fn reduce(_: &Self::Model, _: &(), _: &(), _: &crate::Input<()>, _: &Ctx<'_>) -> ((), Vec<Intent>) { ((), Vec::new()) }
    fn pointed(_: &Self::Model, _: &(), _: &()) -> Option<()> { None }
    fn drawn(_: &Self::Model, _: &()) -> Vec<crate::Drawn> { Vec::new() }
    fn tooltip(_: &Self::Model, _: &(), _: &(), _: Option<Rect>) -> Option<crate::Tooltip> { None }
}
