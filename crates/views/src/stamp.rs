use dataset::State;
use widget_models::bars::{BarsDelta, BarsModel};
use widget_models::breakdown::{BreakdownDelta, BreakdownModel};
use widget_models::card::{CardDelta, CardModel};
use widget_data::model::{Model, Valid};
use widget_models::flow::{FlowDelta, FlowModel};
use widget_models::heat::{MatrixDelta, MatrixModel};
use widget_models::meter::{MeterDelta, MeterModel};
use widget_models::table::{TableModel, TableModelDelta};
use widget_models::upgrades::{UpgradesDelta, UpgradesModel};

use crate::{Beside, Options, PerHour, Population};

pub(crate) const UNSTAMPED: i32 = i32::MAX;

pub trait Stamp: Model + Sized {
    fn at(hour: i32) -> Self::Delta;
}

impl Stamp for BarsModel {
    fn at(hour: i32) -> BarsDelta {
        BarsDelta { hour: Some(hour), ..BarsDelta::default() }
    }
}

impl Stamp for TableModel {
    fn at(hour: i32) -> TableModelDelta {
        TableModelDelta { hour: Some(hour), ..TableModelDelta::default() }
    }
}

impl Stamp for MeterModel {
    fn at(hour: i32) -> MeterDelta {
        MeterDelta { hour: Some(hour), ..MeterDelta::default() }
    }
}

impl Stamp for BreakdownModel {
    fn at(hour: i32) -> BreakdownDelta {
        BreakdownDelta { hour: Some(hour), ..BreakdownDelta::default() }
    }
}

impl Stamp for CardModel {
    fn at(hour: i32) -> CardDelta {
        CardDelta { hour: Some(hour), meters: MeterModel::at(hour), ..CardDelta::default() }
    }
}

impl Stamp for FlowModel {
    fn at(hour: i32) -> FlowDelta {
        FlowDelta { hour: Some(hour), ..FlowDelta::default() }
    }
}

impl Stamp for MatrixModel {
    fn at(hour: i32) -> MatrixDelta {
        MatrixDelta { hour: Some(hour), ..MatrixDelta::default() }
    }
}

impl Stamp for UpgradesModel {
    fn at(hour: i32) -> UpgradesDelta {
        UpgradesDelta { hour: Some(hour), ..UpgradesDelta::default() }
    }
}

pub fn stamp<M: Stamp>(model: &mut Valid<M>, hour: i32) -> Result<(), String> {
    model.apply(&M::at(hour)).map_err(|e| e.to_string())
}

pub fn project<M: Stamp>(program: PerHour<M>, options: &Options, state: &State, population: &Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<M>, crate::Blocked> {
    let stamped = program(options, state, population, beside, UNSTAMPED).ok().and_then(|mut model| stamp(&mut model, hour).is_ok().then_some(model));
    stamped.map_or_else(|| program(options, state, population, beside, hour), Ok)
}
