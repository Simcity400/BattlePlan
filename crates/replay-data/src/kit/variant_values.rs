use crate::kit::value::value_struct;

pub use game_values::equipment::{
    VariantBonusSource, VariantMissionStats, VariantModuleMissionExclusion, VariantNamedBonus,
    VariantStatEntry,
};
pub type VariantDesignState = game_values::equipment::VariantDesignState<u64>;
type NativeVariantDesignState = game_values::equipment::VariantDesignState;
value_struct!(VariantStatEntry {
    index: u32,
    value: i64
});
value_struct!(VariantModuleMissionExclusion {
    module_token: u32,
    mask: u32
});
value_struct!(VariantMissionStats { mask: u32, stats: Vec<VariantStatEntry> });
value_struct!(VariantNamedBonus { owner: u32, handle: u32, name: Vec<u8>, description: Vec<u8> });
macro_rules! stored_bonus_source {
    ($($field:ident: $field_ty:ty),+) => {
        impl crate::kit::checkpoint::values::CheckpointValue for VariantBonusSource {
            const MINIMUM_BYTES: usize = 0_usize $(.saturating_add(<$field_ty as crate::kit::checkpoint::values::CheckpointValue>::MINIMUM_BYTES))+;
            fn encode(&self, output: &mut Vec<u8>) -> std::io::Result<()> {
                $(<$field_ty as crate::kit::checkpoint::values::CheckpointValue>::encode(&self.$field, output)?;)+
                Ok(())
            }
            fn decode(input: &mut crate::kit::codec::Decoder<'_>) -> std::io::Result<Self> {
                Ok(Self { $($field: <$field_ty as crate::kit::checkpoint::values::CheckpointValue>::decode(input)?,)+ trait_name: None })
            }
        }
        impl crate::kit::value::Value for VariantBonusSource {
            #[cfg(any(test, feature = "test-support"))]
            const STRUCT_FIELDS: usize = [$(stringify!($field)),+].len();
            const MINIMUM_ENCODED_BYTES: usize = 0_usize $(.saturating_add(<$field_ty as crate::kit::value::Value>::MINIMUM_ENCODED_BYTES))+;
            const HAS_STEPS: bool = crate::kit::value::any(&[$(<$field_ty as crate::kit::value::Value>::HAS_STEPS),+]);
            fn heap_bytes(&self) -> usize {
                0 $(+ <$field_ty as crate::kit::value::Value>::heap_bytes(&self.$field))+ + <Option<Vec<u8>> as crate::kit::value::Value>::heap_bytes(&self.trait_name)
            }
            fn round_display(&mut self) {
                $(crate::kit::value::round_field(&mut self.$field, None);)+
            }
            fn recorded_bytes(&self) -> std::io::Result<usize> {
                let size = 0;
                $(let size = crate::kit::__allocation::add(size, <$field_ty as crate::kit::value::Value>::recorded_bytes(&self.$field)?)?;)+
                Ok(size)
            }
            fn encoded_bytes(&self) -> std::io::Result<usize> {
                let size = 0;
                $(let size = crate::kit::__allocation::add(size, <$field_ty as crate::kit::value::Value>::encoded_bytes(&self.$field)?)?;)+
                Ok(size)
            }
            fn try_clone(&self) -> std::io::Result<Self> {
                Ok(Self { $($field: <$field_ty as crate::kit::value::Value>::try_clone(&self.$field)?,)+ trait_name: <Option<Vec<u8>> as crate::kit::value::Value>::try_clone(&self.trait_name)? })
            }
            fn encode_reserved(&self, output: &mut Vec<u8>) -> std::io::Result<()> {
                $(crate::kit::value::encode_field::<$field_ty>(&self.$field, None, output)?;)+
                Ok(())
            }
            fn decode(input: &mut crate::kit::codec::Decoder<'_>) -> std::io::Result<Self> {
                Ok(Self { $($field: <$field_ty as crate::kit::value::Value>::decode(input)?,)+ trait_name: None })
            }
            fn visit_field_gaps(&self, visit: &mut dyn FnMut(&'static str)) {
                $(<$field_ty as crate::kit::value::Value>::visit_field_gaps(&self.$field, visit);)+
            }
        }
    };
}
stored_bonus_source!(named: Option<VariantNamedBonus>, idea: Option<Vec<u8>>, idea_token: Option<u32>, stats: Vec<VariantStatEntry>, terrain_attrition: Vec<i64>);
macro_rules! design_value {
    ($state:ty, $sources:ty) => { value_struct!($state {
    parent: Option<u64>, max_version: u8, is_frame: u8, manpower: i32,
    auto_upgraded: u8, highlight: u8, can_upgrade_type: u8,
    can_upgrade_variant: u8, can_upgrade_modules: u8, role_icon_index: i32,
    division_names_group: Option<Vec<u8>>, pending_parent_version: i16,
    module_priority_sum: i32, module_mission_exclusions: Vec<VariantModuleMissionExclusion>,
    terrain_attrition: Vec<i64>, niches: Vec<u32>, build_cost: i64,
    build_resources: Vec<VariantStatEntry>, design_team: u64, design_team_serialized: bool, design_team_traits: i32,
    design_team_bonus: Vec<VariantStatEntry>, named_bonuses: Vec<u32>,
    bonus_sources: $sources, named_sources: $sources, mission_stats: Vec<VariantMissionStats>, stat_cache: Vec<VariantStatEntry>
    }); };
}
design_value!(VariantDesignState, Vec<u64>);
design_value!(NativeVariantDesignState, Vec<VariantBonusSource>);
opaque_value!(VariantDesignState);
opaque_value!(std::sync::Arc<VariantDesignState>);

opaque_value!(VariantBonusSource);
