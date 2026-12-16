use crate::equipment;
pub use content_reader_script::sub_units::{SubUnit, SubUnits};
use content_reader_layers::{ResolvedLayers, script_files};
use std::io;

pub fn sub_units(layers: &ResolvedLayers) -> io::Result<SubUnits> {
    layers
        .retained_product("sub-unit database", 1, &[], |layers| {
            let mut hasher = content_reader_layers::disk_cache::KeyHasher::new();
            hasher.update_str("combat");
            hasher.update_str("sub_units");
            hasher.update_u32(1);
            hasher.update_fixed(&layers.context_digest());
            hasher.update_u8(u8::from(content_reader_layers::content::is_strict()));
            layers.cached_serde_lazy(
                "combat",
                "sub_units",
                1,
                hasher.finish(),
                read_sub_units,
            )
        })
        .map(|units| units.as_ref().clone())
}

fn read_sub_units(layers: &ResolvedLayers) -> io::Result<SubUnits> {
    let paths = sub_unit_files(layers)?;
    let raw_paths: Vec<Vec<u8>> = paths.iter().map(|p| p.as_bytes().to_vec()).collect();
    let texts: Vec<String> = paths.iter().map(|p| p.text().into_owned()).collect();
    let tables = engine_executable::executable_tables::current();
    let parsed: Vec<content_reader_script::sub_units::ParsedSubUnitFile> =
        layers.scan_paths_uncovered_indexed(&raw_paths, |idx, bytes| {
            engine_executable::executable_tables::scope(tables, || {
                SubUnits::parse_file(bytes, &texts[idx])
            })
        })?;
    let mut indices = SubUnits::default();
    for file in parsed {
        indices.apply_file(file);
    }
    Ok(indices)
}

pub fn sub_unit_files(layers: &ResolvedLayers) -> io::Result<Vec<script_files::ScriptPath>> {
    let mut files = Vec::new();
    for directory in SUB_UNIT_DIRECTORIES {
        files.extend(script_files::paths(layers, directory, Some(".txt"))?);
    }
    Ok(files)
}

pub const SUB_UNIT_DIRECTORIES: [&str; 4] = [
    "common/units/unit_modifiers/",
    "common/unit_tags/",
    "common/units/critical_parts/",
    "common/units/",
];



pub trait AirWings {
    fn air_carrier_capable(
        &self,
        name: &[u8],
        equipment: &equipment::Database,
    ) -> Result<bool, String>;
    fn air_wing_sizes(
        &self,
        name: &[u8],
        equipment: &equipment::Database,
    ) -> Result<[i32; 4], String>;
}

impl AirWings for SubUnits {
    fn air_carrier_capable(
        &self,
        name: &[u8],
        equipment: &equipment::Database,
    ) -> Result<bool, String> {
        let wing = self.air_wing(name)?;
        match &wing.first_requirement {
            None => Ok(false),
            Some(required) => equipment
                .named(required)
                .map(|item| item.carrier_capable)
                .ok_or_else(|| {
                    format!(
                        "sub-unit {} requires unknown equipment {}",
                        String::from_utf8_lossy(name),
                        String::from_utf8_lossy(required)
                    )
                }),
        }
    }
    fn air_wing_sizes(
        &self,
        name: &[u8],
        equipment: &equipment::Database,
    ) -> Result<[i32; 4], String> {
        let wing = self.air_wing(name)?;
        let categories = self.category(name)?;
        if categories & 0x1f_0037_fc00 == 0 {
            return Ok([0; 4]);
        }
        let mut sizes = wing.sizes;
        if let Some(required) = &wing.first_requirement {
            let required = equipment.named(required).ok_or_else(|| {
                format!(
                    "sub-unit {} requires unknown equipment {}",
                    String::from_utf8_lossy(name),
                    String::from_utf8_lossy(required)
                )
            })?;
            if sizes[0] == 0 {
                sizes[0] = 100;
            }
            if required.carrier_capable {
                if sizes[1] == 0 {
                    sizes[1] = 10;
                }
            } else if categories & 0x1c_0001_0000 == 0 {
                sizes[1] = 0;
            }
        }
        Ok(sizes)
    }
}
