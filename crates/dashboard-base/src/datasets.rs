use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use dashboard_follow::panel::{ProductStep, Typed};
use dataset::{Descriptor, Identities, Params, State};
use playhead::Declared;

use crate::Source;
use crate::products::LoadContext;
use crate::products::at_hour::{AtHour, TypedProduct, typed_product, typed_reply};

pub trait Dataset: 'static {
    type Product: AtHour;
    const DESCRIPTOR: &'static Descriptor;

    fn params(branch: u64, params: &Params) -> <Self::Product as AtHour>::Params;

    fn state(reply: &<Self::Product as AtHour>::Reply, identities: &Identities, hour: i32) -> State;
}

pub struct Context {
    pub source: Arc<Source>,
    pub load: LoadContext,
    pub branch: u64,
    pub identities: Arc<Identities>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    pub steps: u64,
    pub replies: u64,
    pub states: u64,
    pub changed: u64,
}

pub trait Evaluate: Send {
    fn counts(&self) -> Counts;

    fn step(&mut self, hour: i32, step: Option<ProductStep<'_>>) -> Option<Arc<State>>;

    fn lanes(&self) -> &[Declared];

    fn cold(&self, hour: i32) -> Arc<State>;
}

pub struct Entry {
    pub descriptor: &'static Descriptor,
    pub open: fn(&Context, &Params) -> Result<Box<dyn Evaluate>, String>,
}

#[linkme::distributed_slice]
pub static EVALUATORS: [Entry];

pub fn evaluator(name: &str) -> Option<&'static Entry> {
    EVALUATORS.iter().find(|entry| entry.descriptor.name == name)
}

#[macro_export]
macro_rules! dataset {
    ($dataset:ty) => {
        const _: () = {
            #[$crate::datasets::linkme::distributed_slice($crate::datasets::EVALUATORS)]
            #[linkme(crate = $crate::datasets::linkme)]
            static ENTRY: $crate::datasets::Entry = $crate::datasets::Entry {
                descriptor: <$dataset as $crate::datasets::Dataset>::DESCRIPTOR,
                open: $crate::datasets::open::<$dataset>,
            };
        };
    };
}

pub use linkme;

struct Evaluator<D: Dataset> {
    product: TypedProduct<D::Product>,
    identities: Arc<Identities>,
    cancelled: AtomicBool,
    version: Option<u64>,
    hour: Option<i32>,
    lanes: Vec<Declared>,
    state: Option<Arc<State>>,
    counts: Counts,
}

fn refused(reason: impl Into<Arc<str>>) -> State {
    State { table: widget_core::model::Table::default(), missing: Some(reason.into()) }
}

fn of<D: Dataset>(typed: &Typed, identities: &Identities, hour: i32) -> State {
    match typed_reply::<<D::Product as AtHour>::Reply>(typed) {
        Ok(reply) => D::state(reply, identities, hour),
        Err(reason) => refused(reason),
    }
}

impl<D: Dataset> Evaluate for Evaluator<D>
where
    <D::Product as AtHour>::Params: Sync,
    <D::Product as AtHour>::Context: Sync,
{
    fn step(&mut self, hour: i32, step: Option<ProductStep<'_>>) -> Option<Arc<State>> {
        let read = (self.product.advance)(hour, true, &self.cancelled, step);
        if read.pending {
            return None;
        }
        self.counts.steps += 1;
        self.lanes = read.lanes;
        let version = read.typed.as_ref().map(|t| t.version());
        let renamed = self.hour.is_none_or(|last| hour < last || self.identities.changes_in(last, hour));
        let previous = self.hour.replace(hour);
        if previous.is_some() && version.is_some() && version == self.version && !renamed {
            return self.state.clone();
        }
        if version != self.version {
            self.counts.replies += 1;
        }
        self.version = version;
        self.counts.states += 1;
        let state = match &read.typed {
            Some(typed) => of::<D>(typed, &self.identities, hour),
            None => refused(match read.value.as_ref() {
                Err(reason) => reason.as_str(),
                Ok(_) => "The product held no typed reply",
            }),
        };
        if self.state.as_deref() != Some(&state) {
            self.counts.changed += 1;
            self.state = Some(Arc::new(state));
        }
        self.state.clone()
    }

    fn lanes(&self) -> &[Declared] {
        &self.lanes
    }

    fn counts(&self) -> Counts {
        self.counts
    }

    fn cold(&self, hour: i32) -> Arc<State> {
        let cancelled = AtomicBool::new(false);
        Arc::new(match self.product.cold(hour, &cancelled) {
            Ok(reply) => D::state(&reply, &self.identities, hour),
            Err(error) => refused(crate::products::Finish::refusal(&error)),
        })
    }
}

pub fn open<D: Dataset>(context: &Context, params: &Params) -> Result<Box<dyn Evaluate>, String>
where
    <D::Product as AtHour>::Params: Sync,
    <D::Product as AtHour>::Context: Sync,
{
    let product = typed_product::<D::Product>(&context.source, &context.load, context.branch, D::params(context.branch, params))?;
    Ok(Box::new(Evaluator::<D> {
        product,
        identities: Arc::clone(&context.identities),
        cancelled: AtomicBool::new(false),
        version: None,
        hour: None,
        lanes: Vec::new(),
        state: None,
        counts: Counts::default(),
    }))
}
