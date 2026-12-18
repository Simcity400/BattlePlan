use engine_allocation as allocation;
use replay_rows::codec::{Decoder, invalid_static as invalid, put_varint};
use replay_rows::rows::*;
use replay_rows::value::Value;
use replay_rows::{opaque_value, typed_codec, value_struct};
use std::io;

pub use replay_rows::rows::ZeroSubjectInputs;
mod directed_war;
pub use directed_war::*;
mod map_presentation;
pub use map_presentation::*;
mod template_display_name;
pub use template_display_name::*;

#[doc(hidden)]
pub mod ops {
    use super::*;
    replay_rows::row_ops! {
        RadarCoverage => RadarCoverageRow,
        ProvinceNames => ProvinceNameRow,
        CountryAppearance => CountryAppearanceRow,
        ArmyIconInputs => ArmyIconInputRow,
        ShipModels => ShipModelRow,
        ProvinceUnitOrder => ProvinceUnitOrderRow,
        CharacterPortraits => CharacterPortraitRow,
        LeaderPortraits => LeaderPortraitRow,
        TaskForceCounterInputs => TaskForceCounterInputRow,
        FleetCounterInputs => FleetCounterInputRow,
        CountryCounterInputs => CountryCounterInputRow,
        OrdersGroupCounterInputs => OrdersGroupCounterInputRow,
        LeaderPortraitPaths => LeaderPortraitPathRow,
        NavalBases => NavalBaseRow,
        SimulationFeatures => SimulationFeatureRow,
        CountryVisibility => CountryVisibilityRow,
        StateVisibility => StateVisibilityRow,
        DivisionTemplateIcons => DivisionTemplateIconRow,
        RailwayGunCounterInputs => RailwayGunCounterInputRow,
        LocalPlayer => LocalPlayerRow,
        LandUnitOrder => LandUnitOrderRow,
        FloatingHarborDeployments => FloatingHarborDeploymentRow,
        FacilityMapFlags => FacilityMapFlagRow,
        ReservedCountryNaming => ReservedCountryNamingRow,
        BattleSounds => BattleSoundRow,
    }
}
