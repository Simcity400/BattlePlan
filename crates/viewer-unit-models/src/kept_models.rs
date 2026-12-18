use crate::{
    equipment_graphics::{Decided, Limits, bridge::{CensusRead, Retained}},
    unit_models::UnitModelAssets,
};
use content_reader_equipment_graphics::equipment_graphics::context;
use replay_frame::frame::{DecodedFrame, kept};
use std::{
    cell::{Cell, OnceCell, RefCell},
    collections::{BTreeMap, HashSet},
    sync::Arc,
};
use viewer_unit_reads::aircraft_model::Selected;

#[derive(Default)]
pub struct KeptModels {
    held: Option<Held>,
}

struct Held {
    frame: Arc<DecodedFrame>,
    decided: Decided,
    geography: Result<context::Prepared, String>,
    census: Option<Result<Arc<Retained>, String>>,
    models: kept::Kept<(u64, u32), Option<String>, CensusRead>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ModelsMade {
    pub kept: usize,
    pub chosen: usize,
}

impl KeptModels {
    pub fn session<R>(
        &mut self,
        assets: &UnitModelAssets,
        frame: &DecodedFrame,
        limits: Limits<'_>,
        run: impl FnOnce(&dyn Fn(u64, u32) -> Selected) -> R,
    ) -> (R, Decided, ModelsMade) {
        let now = Arc::new(frame.clone());
        let geography = assets.aircraft_geography(frame);
        let held = self.held.take().filter(|held| {
            held.geography == geography && limits.decide_the_same(&held.decided)
        });
        let (then, models, was) = match held {
            Some(held) => (held.frame, held.models, held.census),
            None => (Arc::clone(&now), kept::Kept::indexed(), None),
        };
        let census = OnceCell::new();
        let made = Cell::new(ModelsMade::default());
        let (out, models) = {
            let census_now = || census.get_or_init(|| assets.census(frame));
            let changed = |read: &CensusRead| match (&was, census_now()) {
                (Some(Ok(was)), Ok(is)) => !(Arc::ptr_eq(was, is) || was.same_read(is, read)),
                (Some(Err(was)), Err(is)) => was != is,
                _ => true,
            };
            let between = kept::Between::new(&then, &now);
            let models = RefCell::new(models.hour(&between, &changed));
            let refused = RefCell::new(BTreeMap::<(u64, u32), String>::new());
            let asked = RefCell::new(HashSet::<(u64, u32)>::new());
            let model = |variant: u64, country: u32| -> Selected {
                let key = (variant, country);
                let first = asked.borrow_mut().insert(key);
                let held = models.borrow_mut().get(&key);
                if let Some(held) = held {
                    if first {
                        made.set(ModelsMade { kept: made.get().kept + 1, ..made.get() });
                    }
                    return Ok((*held.value).clone());
                }
                if let Some(why) = refused.borrow().get(&key) {
                    return Err(why.clone());
                }
                let (chosen, reads) = kept::record::<CensusRead, _>(frame, || {
                    assets.aircraft_entity(frame, limits, variant, country)
                });
                made.set(ModelsMade { chosen: made.get().chosen + 1, ..made.get() });
                match chosen {
                    Ok(entity) => {
                        if reads.iter().any(|read| matches!(read, kept::Read::Derived(_))) {
                            census_now();
                        }
                        models.borrow_mut().put(key, entity.clone(), reads);
                        Ok(entity)
                    }
                    Err(why) => {
                        refused.borrow_mut().insert(key, why.clone());
                        Err(why)
                    }
                }
            };
            let out = run(&model);
            (out, models.into_inner().finish())
        };
        let decided = limits.decided();
        self.held = Some(Held {
            frame: now,
            decided: decided.clone(),
            geography,
            census: census.into_inner(),
            models,
        });
        (out, decided, made.get())
    }
}
