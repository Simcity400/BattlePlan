use std::{
    collections::{BTreeMap, BTreeSet},
    io,
};

use crate::{
    ResolvedLayers,
    map::ProvinceDefinition,

    states,
    terrain::DefaultMap,
};

#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct Content {
    continent_by_state: BTreeMap<u32, Option<String>>,
}

pub fn state_continent(
    provinces: &[u32],
    definitions: &BTreeMap<u32, ProvinceDefinition>,
    coastal: &BTreeSet<u32>,
    continents: &[String],
) -> Option<String> {
    let mut chosen = None;
    for province in provinces {
        if chosen.is_none()
            && let Some(index) = definitions
                .get(province)
                .and_then(|definition| definition.continent.checked_sub(1))
            && let Some(name) = continents.get(usize::from(index))
        {
            chosen = Some(name.clone());
        }
        if coastal.contains(province) {
            break;
        }
    }
    chosen
}

impl Content {
    pub fn state_continent(&self, state: u32) -> Result<Option<String>, String> {
        self.continent_by_state
            .get(&state)
            .cloned()
            .ok_or_else(|| format!("capital state {state} is absent from content"))
    }

    pub fn load(
        layers: &ResolvedLayers,
        default_map: &DefaultMap,
        provinces: &BTreeMap<u32, ProvinceDefinition>,
        defines: &crate::defines::Defines,
    ) -> io::Result<Self> {
        let continents = content_reader_map::continents::names(&layers.read(&default_map.file("continent")?)?)?;
        let coastal: BTreeSet<u32> =
            crate::map::definition_rows(&layers.read(&default_map.file("definitions")?)?)?
                .into_iter()
                .filter(|row| row.coastal && row.kind() != Some(crate::map::ProvinceKind::Sea))
                .map(|row| u32::from(row.id))
                .collect();
        Ok(Self {
            continent_by_state: states::read(layers, defines, provinces, &content_reader_key_names::key_name_products::key_names_source(content_reader_defines::defines::read))?
                .0
                .definitions()
                .iter()
                .map(|(id, state)| {
                    (
                        *id,
                        state_continent(&state.provinces, provinces, &coastal, &continents),
                    )
                })
                .collect(),
        })
    }
}

