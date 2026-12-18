use engine_allocation as allocation;
use replay_rows::codec::{Decoder, invalid_static as invalid, put_varint};
use replay_rows::rows::*;
use replay_rows::value::Value;
use replay_rows::{typed_codec, value_struct};
use std::io;

pub use replay_rows::rows::SunkShipEntry;
mod naval_weather;
pub use naval_weather::*;
mod temperature_content;
pub use temperature_content::*;
pub mod temperature;

#[doc(hidden)]
pub mod ops {
    use super::*;
    replay_rows::row_ops! {
        SunkConvoys => SunkConvoyRow,
        NavalResults => NavalResultRow,
        NavalResultMembers => NavalResultMemberRow,
        NavalResultCountries => NavalResultCountryRow,
        SunkShips => SunkShipsRow,
        WeatherRegions => WeatherRegionRow,
        WeatherProvinces => WeatherProvinceRow,
        TemperatureContent => TemperatureContentRow,
        NavalSupremacy => NavalSupremacyRow,
        NavalRegionAccess => NavalRegionAccessRow,
        NavalMineLevels => NavalMineLevelRow,
        TaskForceMapMotion => TaskForceMapMotionRow,
        NavalProvinceCombats => NavalProvinceCombatRow,
        NavalCombatTransfers => NavalCombatTransferRow,
        NavalTransferUnits => NavalTransferUnitRow,
        TaskForceMissions => TaskForceMissionRow,
        NavalResultSources => NavalResultSourceRow,
    }
}
