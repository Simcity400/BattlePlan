use content_reader_script::sub_units::SubUnits;

use crate::catalogue::Catalogue;
use crate::products::LoadContext;
use crate::Source;

pub use recording_facts::groups::group_key;

pub fn groups(source: &Source, load: &LoadContext) -> dataset::army::Groups {
    let catalogue = load.content.as_ref().and_then(|options| crate::catalogue::catalogue(source, options).ok());
    let units = catalogue.as_ref().and_then(|catalogue| content_reader_key_names::unit_leader::sub_units(&catalogue.content.layers).ok());
    recording_facts::groups::groups(units.as_ref(), catalogue.as_deref().map(|catalogue| &*catalogue.localisation))
}

pub fn group_label(units: Option<&SubUnits>, catalogue: Option<&Catalogue>, name: &str) -> (String, String, Option<String>) {
    recording_facts::groups::group_label(units, catalogue.map(|catalogue| &*catalogue.localisation), name)
}
