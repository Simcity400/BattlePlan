use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use dataset::{Descriptor, Identities, Params, State};

use crate::Source;
use crate::products::LoadContext;
use crate::products::at_hour::{AtHour, TypedProduct, typed_product};

pub trait Dataset: 'static {
    type Product: AtHour;

    fn params(branch: u64, params: &Params) -> <Self::Product as AtHour>::Params;

    fn state(descriptor: &'static Descriptor, reply: &<Self::Product as AtHour>::Reply, identities: &Identities, hour: i32) -> State;
}

pub struct Context {
    pub source: Arc<Source>,
    pub load: LoadContext,
    pub branch: u64,
    pub identities: Arc<Identities>,
}

pub trait Evaluate: Send {
    fn cold(&self, hour: i32) -> Arc<State>;
}

struct Evaluator<D: Dataset> {
    product: TypedProduct<D::Product>,
    descriptor: &'static Descriptor,
    identities: Arc<Identities>,
}

fn refused(reason: impl Into<Arc<str>>) -> State {
    State::with_missing(widget_core::model::Table::default(), reason)
}

impl<D: Dataset> Evaluate for Evaluator<D>
where
    <D::Product as AtHour>::Params: Sync,
    <D::Product as AtHour>::Context: Sync,
{
    fn cold(&self, hour: i32) -> Arc<State> {
        let cancelled = AtomicBool::new(false);
        Arc::new(match self.product.cold(hour, &cancelled) {
            Ok(reply) => D::state(self.descriptor, &reply, &self.identities, hour),
            Err(error) => refused(crate::products::Finish::refusal(&error)),
        })
    }
}

pub fn open<D: Dataset>(context: &Context, descriptor: &'static Descriptor, params: &Params) -> Result<Box<dyn Evaluate>, String>
where
    <D::Product as AtHour>::Params: Sync,
    <D::Product as AtHour>::Context: Sync,
{
    let product = typed_product::<D::Product>(&context.source, &context.load, context.branch, D::params(context.branch, params))?;
    Ok(Box::new(Evaluator::<D> { product, descriptor, identities: Arc::clone(&context.identities) }))
}
